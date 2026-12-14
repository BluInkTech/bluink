-- SPDX-License-Identifier: MPL-2.0

-- One row per facet target, independent of the number of owning pages.
CREATE TABLE page_facet_count (
    kind TEXT NOT NULL CHECK (kind IN ('tag','label')),
    target_id INTEGER NOT NULL REFERENCES entity(id),
    usage_count INTEGER NOT NULL CHECK (usage_count >= 0),
    PRIMARY KEY (kind, target_id)
) STRICT, WITHOUT ROWID;

CREATE TRIGGER page_facet_relation_added AFTER INSERT ON relation
WHEN new.kind IN ('tag','label') AND EXISTS (
    SELECT 1 FROM item INDEXED BY item_query_header
    WHERE id=new.source_id AND type='page' AND state='active'
)
BEGIN
    INSERT INTO page_facet_count VALUES (new.kind,new.target_id,1)
    ON CONFLICT (kind,target_id) DO UPDATE SET usage_count=usage_count+1;
END;

CREATE TRIGGER page_facet_relation_removed AFTER DELETE ON relation
WHEN old.kind IN ('tag','label') AND EXISTS (
    SELECT 1 FROM item INDEXED BY item_query_header
    WHERE id=old.source_id AND type='page' AND state='active'
)
BEGIN
    UPDATE page_facet_count SET usage_count=usage_count-1
    WHERE kind=old.kind AND target_id=old.target_id;
END;

-- The target may already have projected edges if the owner was missing.
CREATE TRIGGER page_facet_owner_added AFTER INSERT ON item
WHEN new.type='page' AND new.state='active'
BEGIN
    INSERT INTO page_facet_count
    SELECT kind,target_id,1 FROM relation
    WHERE source_id=new.id AND kind IN ('tag','label')
    ON CONFLICT (kind,target_id) DO UPDATE SET usage_count=usage_count+1;
END;

CREATE TRIGGER page_facet_owner_removed AFTER DELETE ON item
WHEN old.type='page' AND old.state='active'
BEGIN
    UPDATE page_facet_count SET usage_count=usage_count-1
    WHERE (kind,target_id) IN (
        SELECT kind,target_id FROM relation
        WHERE source_id=old.id AND kind IN ('tag','label')
    );
END;

CREATE TRIGGER page_facet_owner_changed AFTER UPDATE OF header_json ON item
WHEN (old.type='page' AND old.state='active') <> (new.type='page' AND new.state='active')
BEGIN
    UPDATE page_facet_count SET usage_count=usage_count-1
    WHERE old.type='page' AND old.state='active' AND (kind,target_id) IN (
        SELECT kind,target_id FROM relation
        WHERE source_id=old.id AND kind IN ('tag','label')
    );
    INSERT INTO page_facet_count
    SELECT kind,target_id,1 FROM relation
    WHERE new.type='page' AND new.state='active'
      AND source_id=new.id AND kind IN ('tag','label')
    ON CONFLICT (kind,target_id) DO UPDATE SET usage_count=usage_count+1;
END;
