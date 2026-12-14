-- SPDX-License-Identifier: MPL-2.0
-- Canonical portable mappings and durable cross-store checkpoint recovery.

CREATE TABLE project_record (
    path TEXT PRIMARY KEY,
    canonical_json TEXT NOT NULL CHECK (json_valid(canonical_json)),
    revision TEXT NOT NULL,
    generation INTEGER NOT NULL CHECK (generation >= 0)
) STRICT, WITHOUT ROWID;

CREATE TABLE asset (
    oid TEXT PRIMARY KEY CHECK (length(oid) = 64 AND oid NOT GLOB '*[^0-9a-f]*'),
    size INTEGER NOT NULL CHECK (size >= 0),
    local_available INTEGER NOT NULL CHECK (local_available IN (0, 1))
) STRICT, WITHOUT ROWID;

CREATE TABLE asset_path (
    path TEXT PRIMARY KEY,
    owner_id INTEGER REFERENCES entity(id),
    oid TEXT NOT NULL REFERENCES asset(oid),
    generation INTEGER NOT NULL CHECK (generation >= 0)
) STRICT, WITHOUT ROWID;
CREATE INDEX asset_path_by_owner ON asset_path(owner_id);
CREATE INDEX asset_path_by_object ON asset_path(oid);

CREATE TABLE dirty_path (
    path TEXT PRIMARY KEY,
    generation INTEGER NOT NULL CHECK (generation >= 0),
    operation TEXT NOT NULL CHECK (operation IN ('upsert', 'delete')),
    -- A 'relation' path is an edge file, captured from its bucket's relation rows.
    source_kind TEXT NOT NULL CHECK (source_kind IN ('item', 'record', 'asset', 'relation')),
    item_id INTEGER REFERENCES entity(id),
    revision_uuid TEXT,
    CHECK ((source_kind = 'item' AND operation = 'upsert') =
           (item_id IS NOT NULL AND revision_uuid IS NOT NULL))
) STRICT, WITHOUT ROWID;
CREATE INDEX dirty_path_by_generation ON dirty_path(generation, path);
CREATE INDEX dirty_path_by_item ON dirty_path(item_id);

CREATE TABLE object_pin (
    owner_kind TEXT NOT NULL,
    owner_id TEXT NOT NULL,
    object_kind TEXT NOT NULL CHECK (object_kind IN ('git', 'asset')),
    object_id TEXT NOT NULL,
    PRIMARY KEY (owner_kind, owner_id, object_kind, object_id)
) STRICT, WITHOUT ROWID;
CREATE INDEX object_pin_by_object ON object_pin(object_kind, object_id);

CREATE TRIGGER release_render_pins AFTER DELETE ON render_lease BEGIN
    DELETE FROM object_pin WHERE owner_kind='render' AND owner_id=old.id;
END;

CREATE TABLE git_state (
    singleton INTEGER PRIMARY KEY CHECK (singleton = 1),
    expected_head TEXT
) STRICT;
INSERT INTO git_state VALUES (1, NULL);

-- A row exists only while its ref publication still needs acknowledgement.
-- A checkpoint lists the dirty path generations it read, so acknowledging it
-- clears only those; saves made while it was built stay dirty.
CREATE TABLE git_operation (
    id TEXT PRIMARY KEY,
    captured_json TEXT CHECK (captured_json IS NULL OR json_valid(captured_json)),
    expected_head TEXT,
    candidate_head TEXT NOT NULL,
    recovery_json TEXT NOT NULL CHECK (json_valid(recovery_json))
) STRICT, WITHOUT ROWID;

-- Rebuildable projections, covered by one exact visible head and named-ref digest.
CREATE TABLE history_commit (
    oid TEXT PRIMARY KEY,
    committed_seconds INTEGER NOT NULL,
    message TEXT NOT NULL,
    position INTEGER
) STRICT, WITHOUT ROWID;
CREATE UNIQUE INDEX history_commit_position ON history_commit(position) WHERE position IS NOT NULL;

CREATE TABLE history_item (
    item_uuid TEXT NOT NULL,
    commit_oid TEXT NOT NULL REFERENCES history_commit(oid) ON DELETE CASCADE,
    PRIMARY KEY (item_uuid, commit_oid)
) STRICT, WITHOUT ROWID;
CREATE INDEX history_item_by_commit ON history_item(commit_oid, item_uuid);

CREATE TABLE history_name (
    ref_name TEXT PRIMARY KEY,
    tag_oid TEXT NOT NULL,
    version_id TEXT NOT NULL,
    title TEXT NOT NULL,
    item_uuid TEXT,
    commit_oid TEXT NOT NULL REFERENCES history_commit(oid),
    validator_version INTEGER NOT NULL
) STRICT, WITHOUT ROWID;
CREATE INDEX history_name_by_item ON history_name(item_uuid, commit_oid);
CREATE INDEX history_name_by_commit ON history_name(commit_oid);

CREATE TABLE history_coverage (
    singleton INTEGER PRIMARY KEY CHECK (singleton = 1),
    head_oid TEXT,
    refs_digest TEXT NOT NULL,
    validator_version INTEGER NOT NULL
) STRICT;

-- Durable confirmation targets for an interrupted push.
CREATE TABLE push_run (
    run_id TEXT PRIMARY KEY,
    destination TEXT NOT NULL,
    targets_json TEXT NOT NULL CHECK (json_valid(targets_json)),
    groups_json TEXT NOT NULL CHECK (json_valid(groups_json)),
    phase TEXT NOT NULL CHECK (phase IN ('staging', 'publishing', 'cleaning')),
    started_ms INTEGER NOT NULL
) STRICT, WITHOUT ROWID;
