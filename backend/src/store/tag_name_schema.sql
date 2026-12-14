-- SPDX-License-Identifier: MPL-2.0

-- Active tags in name order, with their titles. The tag list, Tidy tags and
-- the check for a name already taken read only this, never one item row,
-- header and all, for each tag.
CREATE INDEX item_tag_names ON item(title_sort, uuid, title)
    WHERE type = 'tag' AND state = 'active';
