// SPDX-License-Identifier: MPL-2.0
// Copyright (c) 2023–2026 BluInk

use super::*;

#[test]
fn project_context_reports_fresh_identity_and_start_page_without_an_index() {
    let project = TestProject::new("project-context");
    let app = project.application();
    app.initialize_sync().unwrap();
    let first = execute(&app, "read_project_context", json!({})).unwrap();
    let initial = crate::store::snapshots::read_project_config(&app.root)
        .unwrap()
        .unwrap();
    assert_eq!(first["projectId"], initial["id"]);
    assert_eq!(first["startPage"], initial["startPage"]);
    assert_eq!(first["startPage"]["kind"], "dashboard");
    let all = execute(&app, "list_smart_folders", json!({})).unwrap()[0].clone();
    assert_eq!(first["allNotesId"], all["id"]);
    let desk = execute(
        &app,
        "create_dashboard",
        json!({"folderId": all["id"], "title": "Desk"}),
    )
    .unwrap();
    let page = json!({"kind": "dashboard", "id": desk["id"]});
    let chosen = execute(&app, "set_start_page", json!({"page": page})).unwrap();
    assert_eq!(chosen["startPage"], page);
    // The start page is an ordinary versioned project setting.
    let saved = crate::store::snapshots::read_project_config(&app.root)
        .unwrap()
        .unwrap();
    assert_eq!(saved["startPage"], page);
    for key in ["id", "analytics", "format", "formatVersion"] {
        assert_eq!(saved[key], initial[key]);
    }
    // Choosing it again changes nothing.
    assert_eq!(
        execute(&app, "set_start_page", json!({"page": page})).unwrap(),
        chosen
    );
    // A dashboard archived from another connection is read fresh.
    let other_connection = crate::store::Store::open(&app.root).unwrap();
    crate::store::commands::metadata(
        &other_connection,
        desk["id"].as_str().unwrap(),
        desk["version"].as_str(),
        serde_json::Map::from_iter([("state".to_owned(), json!("archived"))]),
        false,
    )
    .unwrap();
    drop(other_connection);
    assert_eq!(
        execute(&app, "read_project_context", json!({})).unwrap()["startPage"],
        first["startPage"]
    );
    let saved=app.database().unwrap().write(|tx| {
        let saved:(String,String,i64)=tx.query_row("SELECT canonical_json,revision,generation FROM project_record WHERE path='bluink.json'",[],|row|Ok((row.get(0)?,row.get(1)?,row.get(2)?)))?;
        tx.execute("DELETE FROM project_record WHERE path='bluink.json'",[])?;Ok(saved)
    }).unwrap();
    assert!(matches!(
        execute(&app, "read_project_context", json!({})),
        Err(ApplicationError::Internal(_))
    ));
    app.database().unwrap().write(move|tx| {tx.execute("INSERT INTO project_record(path,canonical_json,revision,generation) VALUES ('bluink.json',?1,?2,?3)",rusqlite::params![saved.0,saved.1,saved.2])?;Ok(())}).unwrap();
    app.stop_sync().unwrap();
    project.close().unwrap();
}

#[test]
fn the_project_time_zone_is_a_versioned_setting() {
    let project = TestProject::new("project-timezone");
    let app = project.application();
    app.initialize_sync().unwrap();
    let initial = execute(&app, "read_project_context", json!({})).unwrap();
    assert_eq!(initial["timezone"], "Europe/London");
    let chosen = execute(
        &app,
        "set_project_timezone",
        json!({"timezone": "Asia/Kolkata"}),
    )
    .unwrap();
    assert_eq!(chosen["timezone"], "Asia/Kolkata");
    assert_eq!(chosen["startPage"], initial["startPage"]);
    let saved = crate::store::snapshots::read_project_config(&app.root)
        .unwrap()
        .unwrap();
    assert_eq!(saved["analytics"]["timezone"], "Asia/Kolkata");
    // The day a change counts for follows the new zone.
    assert_eq!(
        app.project_timezone().unwrap().iana_name(),
        Some("Asia/Kolkata")
    );
    for timezone in ["Mars/Olympus", "", "asia/kolkata"] {
        assert!(matches!(
            execute(&app, "set_project_timezone", json!({"timezone": timezone})),
            Err(ApplicationError::InvalidRequest(_))
        ));
    }
    assert!(
        execute(
            &app,
            "set_project_timezone",
            json!({"timezone": "UTC", "offset": 0})
        )
        .is_err()
    );
    app.stop_sync().unwrap();
    project.close().unwrap();
}

#[test]
fn theme_snapshots_support_all_targets_without_initializing_an_index() {
    let project = TestProject::new("theme-settings");
    let app = project.application();
    app.initialize_sync().unwrap();
    let mut hash = None;
    for format in ["pdf", "html", "site"] {
        let theme = execute(
            &app,
            "read_publication_theme",
            json!({"themeId":"classic", "format":format}),
        )
        .unwrap();
        assert_eq!(theme["origin"], "builtin");
        assert_eq!(theme["id"], "classic");
        assert_eq!(
            theme["resolved"]["styles"]["body"]["fontFamily"],
            "source-serif-4"
        );
        assert_eq!(theme["sha256"].as_str().unwrap().len(), 64);
        if let Some(previous) = &hash {
            assert_eq!(&theme["sha256"], previous);
        }
        hash = Some(theme["sha256"].clone());
    }
    let theme = execute(&app, "read_publication_theme", json!({"themeId":"classic", "format":"html",
        "overrides":{"shared":{"root":{"fontSize":"15pt"}},"targets":{"html":{"page":{"measureCharacters":65}}}}
    })).unwrap();
    assert_eq!(theme["resolved"]["rootFontSizePt"], 15.0);
    assert_eq!(theme["resolved"]["page"]["measureCharacters"], 65);
    let invalid_word = execute(&app, "read_publication_theme", json!({"themeId":"classic", "format":"html",
        "overrides":{"shared":{},"targets":{"docx":{"styles":{"body":{"fontSize":{"ref":"missing-word-token"}}}}}}
    })).unwrap_err();
    assert!(
        matches!(invalid_word, ApplicationError::InvalidRequest(ref message) if message.starts_with("Word:") && message.contains("missing-word-token"))
    );
    assert!(matches!(
        execute(
            &app,
            "read_publication_theme",
            json!({"themeId":"classic", "format":"html",
                "overrides":{"shared":{"root":{"fontSize":"1rem"}},"targets":{}}
            })
        ),
        Err(ApplicationError::InvalidRequest(_))
    ));
    assert!(matches!(
        execute(
            &app,
            "read_publication_theme",
            json!({"themeId":"classic", "format":"word"})
        ),
        Err(ApplicationError::InvalidRequest(_))
    ));
    // Keep theme-loading failures distinct from input validation at the adapter.
    assert!(matches!(
        execute(
            &app,
            "read_publication_theme",
            json!({"themeId":"missing", "format":"pdf"})
        ),
        Err(ApplicationError::Internal(_))
    ));
    app.stop_sync().unwrap();
    project.close().unwrap();
}
