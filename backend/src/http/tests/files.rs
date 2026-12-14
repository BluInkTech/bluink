// SPDX-License-Identifier: MPL-2.0
// Copyright (c) 2023–2026 BluInk

use super::support::*;
use axum::{
    body::{Body, Bytes},
    http::{Request, StatusCode, header},
};
use serde_json::{Value, json};
use std::io::{Read, Write};

const PNG: &[u8] = include_bytes!("../../../test-fixtures/one-pixel.png");

fn asset_count(f: &Fixture) -> i64 {
    crate::store::Store::shared(f.root.path())
        .unwrap()
        .read(|tx| {
            Ok(tx.query_row(
                "SELECT count(*) FROM asset_path WHERE path GLOB 'assets/*'",
                [],
                |row| row.get(0),
            )?)
        })
        .unwrap()
}

fn fixture() -> (Fixture, Value, std::path::PathBuf) {
    let f = Fixture::with_options(false, |options| {
        let root = std::path::Path::new(&options.project_root);
        for dir in ["public/assets", "web-fonts"] {
            std::fs::create_dir_all(root.join(dir)).unwrap();
        }
        for (name, body) in [
            ("public/index.html", "<html>Installed UI</html>"),
            ("public/assets/app.css", "body { margin: 0; }"),
            ("public/assets/app.js", "console.log(\"bundle\")"),
            ("public/assets/%2e%2e.css", "literal percent"),
            ("web-fonts/ui.woff2", "font bytes"),
            ("web-fonts/inter.css", "@font-face {}"),
            ("private.txt", "must not be served"),
        ] {
            std::fs::write(root.join(name), body).unwrap();
        }
        options.public_dir = Some(root.join("public").to_string_lossy().into_owned());
        options.web_font_folder = Some(root.join("web-fonts").to_string_lossy().into_owned());
    });
    let page = f.page("Upload owner", "");
    let assets = f.asset_directory(&page["id"]);
    (f, page, assets)
}

#[test]
fn reopening_preserves_configured_static_and_font_resources() {
    let (mut f, _, _) = fixture();
    f.reopen(false);
    for (path, expected) in [
        ("/", "<html>Installed UI</html>"),
        ("/fonts/ui.woff2", "font bytes"),
    ] {
        let (status, _, body) = f.request("GET", path, Body::empty());
        assert_eq!(status, StatusCode::OK, "{path}");
        assert_eq!(body.as_ref(), expected.as_bytes(), "{path}");
    }
}

fn multipart(id: Option<&str>, file: bool, duplicate: bool, mime: &str) -> Vec<u8> {
    multipart_file(id, file.then_some(PNG), duplicate, mime)
}

fn multipart_file(id: Option<&str>, file: Option<&[u8]>, duplicate: bool, mime: &str) -> Vec<u8> {
    let mut body = Vec::new();
    if let Some(id) = id {
        for _ in 0..if duplicate { 2 } else { 1 } {
            write!(
                body,
                "--test\r\nContent-Disposition: form-data; name=\"itemId\"\r\n\r\n{id}\r\n"
            )
            .unwrap();
        }
    }
    if let Some(file) = file {
        write!(body,"--test\r\nContent-Disposition: form-data; name=\"file\"; filename=\"pretend.png\"\r\nContent-Type: {mime}\r\n\r\n").unwrap();
        body.extend_from_slice(file);
        body.extend_from_slice(b"\r\n");
    }
    body.extend_from_slice(b"--test--\r\n");
    body
}

fn upload(f: &Fixture, body: Body) -> (StatusCode, Value) {
    let request = Request::builder()
        .method("POST")
        .uri("/api/upload_asset/?test=1")
        .header(header::CONTENT_TYPE, "multipart/form-data; boundary=test")
        .body(body)
        .unwrap();
    let (status, _, bytes) = f.send(request);
    (status, serde_json::from_slice(&bytes).unwrap())
}

#[test]
fn static_resources_and_note_assets_keep_mime_security_headers_and_confined_paths() {
    let (f, page, _assets) = fixture();
    crate::application::item_writes::write_asset(
        f.root.path(),
        page["id"].as_str().unwrap(),
        "diagram.svg",
        b"<svg/>",
    )
    .unwrap();
    for (route, mime, body) in [
        (
            "/?note=example",
            "text/html; charset=utf-8",
            "<html>Installed UI</html>",
        ),
        (
            "/assets/app.css?build=1",
            "text/css; charset=utf-8",
            "body { margin: 0; }",
        ),
        (
            "/assets/app.js",
            "text/javascript; charset=utf-8",
            "console.log(\"bundle\")",
        ),
        (
            "/assets/%252e%252e.css",
            "text/css; charset=utf-8",
            "literal percent",
        ),
        ("/fonts/ui.woff2", "font/woff2", "font bytes"),
        (
            "/fonts/inter.css",
            "text/css; charset=utf-8",
            "@font-face {}",
        ),
    ] {
        let (status, headers, bytes) = f.request("GET", route, "");
        assert_eq!(status, StatusCode::OK, "{route}");
        assert_eq!(headers[header::CONTENT_TYPE], mime);
        assert_eq!(headers[header::X_CONTENT_TYPE_OPTIONS], "nosniff");
        assert_eq!(headers["referrer-policy"], "no-referrer");
        let policy = headers["content-security-policy"].to_str().unwrap();
        assert!(policy.contains("script-src 'self' 'wasm-unsafe-eval';"));
        assert!(!policy.contains("'unsafe-eval'"));
        assert!(policy.contains("object-src 'none'"));
        assert_eq!(bytes.as_ref(), body.as_bytes());
    }
    let asset = format!("/assets/{}/diagram.svg", page["id"].as_str().unwrap());
    let (status, headers, body) = f.request("GET", &asset, "");
    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers[header::CONTENT_TYPE], "image/svg+xml");
    assert_eq!(body.as_ref(), b"<svg/>");
    for route in [
        "/assets/missing.css",
        "/assets/missing.js",
        "/unknown",
        "/fonts/../private.txt",
        "/assets/%2e%2e%2fprivate.txt",
        "/%5cprivate.txt",
        "/%zz",
        "/%ff",
        "/%00",
        "/C:%2fprivate.txt",
    ] {
        let (status, _, body) = f.request("GET", route, "");
        assert_ne!(status, StatusCode::OK, "{route}");
        assert!(!String::from_utf8_lossy(&body).contains("must not be served"));
    }
    assert_eq!(
        f.request("POST", "/assets/app.js", "").0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        f.request(
            "GET",
            &format!("/assets/{}/missing.svg", page["id"].as_str().unwrap()),
            ""
        )
        .0,
        StatusCode::NOT_FOUND
    );
}

#[test]
fn multipart_uploads_use_content_digests_and_leave_no_partial_files_on_rejection() {
    use sha2::{Digest, Sha256};
    let (f, page, _assets) = fixture();
    let id = page["id"].as_str().unwrap();
    let (status, uploaded) = upload(
        &f,
        Body::from(multipart(Some(id), true, false, "image/png")),
    );
    assert_eq!(status, StatusCode::OK);
    let filename = uploaded["filename"].as_str().unwrap();
    let (status, headers, bytes) = f.request("GET", uploaded["src"].as_str().unwrap(), "");
    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers[header::CONTENT_TYPE], "image/png");
    assert_eq!(
        filename,
        format!(
            "{}.png",
            crate::versioning::checkpoints::digest_hex(&Sha256::digest(&bytes))
        )
    );
    assert_eq!(uploaded["src"], format!("/assets/{id}/{filename}"));
    assert_eq!(uploaded["contentType"], "image/png");
    assert_eq!(uploaded["originalSize"], PNG.len());
    assert_eq!(uploaded["size"], bytes.len());
    assert!(bytes.len() <= PNG.len());
    for (body, error) in [
        (
            multipart(None, true, false, "image/png"),
            "Missing item ID.",
        ),
        (
            multipart(Some(id), false, false, "image/png"),
            "Missing image file.",
        ),
        (
            multipart(Some(id), true, true, "image/png"),
            "ERR_INVALID_UPLOAD",
        ),
        (
            multipart(Some(id), true, false, "image/svg+xml"),
            "Unsupported image type.",
        ),
        (
            b"--test\r\nnot a complete field".to_vec(),
            "ERR_INVALID_UPLOAD",
        ),
    ] {
        let (status, value) = upload(&f, Body::from(body));
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert_eq!(value, json!({"error":error,"diagnostics":[]}));
    }
    assert_eq!(
        f.request("GET", "/api/upload_asset", "").0,
        StatusCode::METHOD_NOT_ALLOWED
    );
    assert_eq!(
        f.error("upload_asset", json!({}), StatusCode::BAD_REQUEST),
        "Expected multipart image upload."
    );
    assert_eq!(asset_count(&f), 0);
}

#[test]
fn only_a_saved_image_is_checkpointed_and_display_copies_stay_local() {
    use image::{
        ExtendedColorType, ImageEncoder,
        codecs::png::{CompressionType, FilterType, PngEncoder},
    };
    let (f, page, _) = fixture();
    let id = page["id"].as_str().unwrap();
    let (_, unused) = upload(
        &f,
        Body::from(multipart(Some(id), true, false, "image/png")),
    );
    let mut original = Vec::new();
    let pixels = vec![32; 320 * 200 * 4];
    PngEncoder::new_with_quality(&mut original, CompressionType::Fast, FilterType::NoFilter)
        .write_image(&pixels, 320, 200, ExtendedColorType::Rgba8)
        .unwrap();
    let (status, image) = upload(
        &f,
        Body::from(multipart_file(
            Some(id),
            Some(&original),
            false,
            "image/png",
        )),
    );
    assert_eq!(status, StatusCode::OK);
    let src = image["src"].as_str().unwrap();
    let filename = image["filename"].as_str().unwrap();
    let master = f.request("GET", src, "").2;
    assert!(master.len() < original.len());
    assert_eq!(image["size"], master.len());
    assert_eq!(image["originalSize"], original.len());
    assert_eq!(
        image::load_from_memory(&master)
            .unwrap()
            .into_rgba8()
            .into_raw(),
        pixels
    );
    let resized = f.request("GET", &format!("{src}?w=160"), "");
    assert_eq!(resized.0, StatusCode::OK);
    assert_eq!(image::load_from_memory(&resized.2).unwrap().width(), 160);
    assert_eq!(
        std::fs::read_dir(f.root.path().join(".cache/images-v1").join(id))
            .unwrap()
            .count(),
        1
    );

    let repo = crate::versioning::checkpoints::open(f.root.path()).unwrap();
    let path = |name| crate::store::assets::owner_path(id, name).unwrap();
    let tree = || repo.head().unwrap().peel_to_tree().unwrap();
    let image_path = path(filename);
    f.call("checkpoint_history", json!({}));
    assert!(tree().get_path(image_path.as_ref()).is_err());
    assert_eq!(asset_count(&f), 0);

    f.call(
        "update_item",
        json!({"id":id,"version":page["version"],"meta":page["meta"],
        "content":{"document":{"type":"doc","content":[{"type":"image","attrs":{"src":src}}]}}}),
    );
    f.call("checkpoint_history", json!({}));
    let tree = tree();
    let saved = tree.get_path(image_path.as_ref()).unwrap();
    assert_eq!(
        repo.find_blob(saved.id()).unwrap().content(),
        master.as_ref()
    );
    assert!(
        tree.get_path(path(unused["filename"].as_str().unwrap()).as_ref())
            .is_err()
    );
    assert!(tree.get_name(".cache").is_none());
    assert_eq!(asset_count(&f), 1);
}

#[test]
fn whole_body_limits_apply_to_fixed_streamed_and_interrupted_uploads() {
    let (f, page, _assets) = fixture();
    let id = page["id"].as_str().unwrap();
    let large = Bytes::from(vec![b'x'; 10 * 1024 * 1024 + 1]);
    let stream = futures_util::stream::iter([
        Ok::<_, std::io::Error>(large.slice(..5_000_000)),
        Ok(large.slice(5_000_000..)),
    ]);
    for body in [Body::from(large), Body::from_stream(stream)] {
        let (status, value) = upload(&f, body);
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert_eq!(
            value,
            json!({"error":"Image upload is larger than 10 MB.","diagnostics":[]})
        );
    }
    let partial = Bytes::from(multipart(Some(id), true, false, "image/png"));
    let interrupted = futures_util::stream::iter([
        Ok(partial),
        Err(std::io::Error::new(
            std::io::ErrorKind::ConnectionReset,
            "client left",
        )),
    ]);
    let (status, value) = upload(&f, Body::from_stream(interrupted));
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(
        value,
        json!({"error":"ERR_INVALID_UPLOAD","diagnostics":[]})
    );
    assert_eq!(asset_count(&f), 0);
    assert_eq!(
        upload(
            &f,
            Body::from(multipart(Some(id), true, false, "image/png"))
        )
        .0,
        StatusCode::OK
    );
}

#[test]
fn disconnected_multipart_socket_leaves_no_asset_and_the_real_listener_stays_usable() {
    let (f, page, _assets) = fixture();
    let id = page["id"].as_str().unwrap();
    let address = f.runtime.block_on(f.app.start_http(Some(0))).unwrap();
    let partial = format!(
        "--test\r\nContent-Disposition: form-data; name=\"itemId\"\r\n\r\n{id}\r\n--test\r\nContent-Disposition: form-data; name=\"file\"; filename=\"partial.png\"\r\nContent-Type: image/png\r\n\r\npartial image"
    );
    let mut socket = std::net::TcpStream::connect(address).unwrap();
    socket
        .set_read_timeout(Some(std::time::Duration::from_secs(5)))
        .unwrap();
    write!(socket,"POST /api/upload_asset HTTP/1.1\r\nHost: localhost\r\nContent-Type: multipart/form-data; boundary=test\r\nContent-Length: {}\r\nExpect: 100-continue\r\n\r\n",partial.len()+4096).unwrap();
    let mut interim = Vec::new();
    let mut byte = [0];
    while !interim.ends_with(b"\r\n\r\n") {
        socket.read_exact(&mut byte).unwrap();
        interim.push(byte[0]);
    }
    assert!(String::from_utf8_lossy(&interim).contains("100 Continue"));
    socket.write_all(partial.as_bytes()).unwrap();
    drop(socket);
    let mut socket = std::net::TcpStream::connect(address).unwrap();
    socket
        .set_read_timeout(Some(std::time::Duration::from_secs(5)))
        .unwrap();
    socket
        .write_all(
            b"POST /api/read_metadata_fields HTTP/1.1\r\nHost: localhost\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}",
        )
        .unwrap();
    let mut response = String::new();
    socket.read_to_string(&mut response).unwrap();
    assert!(response.starts_with("HTTP/1.1 200"));
    assert_eq!(asset_count(&f), 0);
    assert_eq!(
        upload(
            &f,
            Body::from(multipart(Some(id), true, false, "image/png"))
        )
        .0,
        StatusCode::OK
    );
    assert_eq!(asset_count(&f), 0);
}

#[cfg(unix)]
#[test]
fn static_and_asset_upload_paths_reject_symlink_escapes() {
    let (f, page, assets) = fixture();
    let id = page["id"].as_str().unwrap();
    let outside = f.root.path().join("outside");
    std::fs::create_dir(&outside).unwrap();
    std::fs::write(outside.join("secret.txt"), "private outside content").unwrap();
    std::os::unix::fs::symlink(&outside, f.root.path().join("public/assets/linked")).unwrap();
    if assets.exists() {
        std::fs::remove_dir(&assets).unwrap();
    }
    std::fs::create_dir_all(assets.parent().unwrap()).unwrap();
    std::os::unix::fs::symlink(&outside, &assets).unwrap();
    for path in [
        "/assets/linked/secret.txt".to_owned(),
        format!("/assets/{id}/secret.txt"),
    ] {
        assert_eq!(f.request("GET", &path, "").0, StatusCode::NOT_FOUND);
    }
    let (status, value) = upload(
        &f,
        Body::from(multipart(Some(id), true, false, "image/png")),
    );
    assert_eq!(status, StatusCode::OK, "{value}");
    assert_eq!(std::fs::read_dir(outside).unwrap().count(), 1);
}

#[test]
fn image_assets_come_at_a_listed_width_while_the_original_stays() {
    use image::GenericImageView;
    let f = Fixture::new(true);
    let page = f.page("Cover owner", "");
    let mut encoded = std::io::Cursor::new(Vec::new());
    image::RgbImage::from_pixel(900, 450, image::Rgb([40, 80, 120]))
        .write_to(&mut encoded, image::ImageFormat::Jpeg)
        .unwrap();
    let original = encoded.into_inner();
    crate::application::item_writes::write_asset(
        f.root.path(),
        page["id"].as_str().unwrap(),
        "cover.jpg",
        &original,
    )
    .unwrap();
    let url = format!("/assets/{}/cover.jpg", page["id"].as_str().unwrap());
    let (status, headers, body) = f.request("GET", &format!("{url}?w=320"), "");
    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers[header::CONTENT_TYPE], "image/jpeg");
    assert_eq!(
        image::load_from_memory(&body).unwrap().dimensions(),
        (320, 160)
    );
    // Unlisted widths and plain requests get the original, which is unchanged.
    for path in [format!("{url}?w=300"), url] {
        let (status, _, body) = f.request("GET", &path, "");
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body.as_ref(), original.as_slice());
    }
    // The copy lives in the rebuildable cache, not beside the original.
    assert_eq!(asset_count(&f), 1);
}
