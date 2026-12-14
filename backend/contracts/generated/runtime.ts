// SPDX-License-Identifier: MIT
// See backend/contracts/LICENSE.
// Generated from Rust; do not edit.
// Run npm run contracts:generate from the repository root.

export const rpcMethods = {
  approve_export_theme: 'POST',
  archive_dashboard: 'POST',
  archive_smart_folder: 'POST',
  archive_snippet: 'POST',
  cancel_export: 'POST',
  checkpoint_history: 'POST',
  configure_sync: 'POST',
  create_dashboard: 'POST',
  create_export: 'POST',
  create_facet: 'POST',
  create_from_setup: 'POST',
  create_item: 'POST',
  create_named_version: 'POST',
  create_property: 'POST',
  create_publication_theme: 'POST',
  create_smart_folder: 'POST',
  create_snippet: 'POST',
  create_tag: 'POST',
  create_writing_goal: 'POST',
  delete_publication_theme: 'POST',
  duplicate_publication_theme: 'POST',
  history_client_activity: 'POST',
  list_dashboards: 'POST',
  list_decisions: 'POST',
  list_facets: 'POST',
  list_publication_themes: 'POST',
  list_smart_folders: 'POST',
  list_tags: 'POST',
  merge_item_draft: 'POST',
  merge_tags: 'POST',
  mutate_note_task: 'POST',
  name_device: 'POST',
  preview_decision: 'POST',
  preview_history_restore: 'POST',
  preview_publication_theme: 'POST',
  query_items: 'POST',
  query_label_passages: 'POST',
  query_note_tasks: 'POST',
  query_snippets: 'POST',
  read_calendar_buckets: 'POST',
  read_changes: 'POST',
  read_dashboard: 'POST',
  read_dashboard_analytics: 'POST',
  read_dashboard_day_details: 'POST',
  read_device_labels: 'POST',
  read_export: 'POST',
  read_facet_counts: 'POST',
  read_history: 'POST',
  read_history_item: 'POST',
  read_history_status: 'POST',
  read_item: 'POST',
  read_items: 'POST',
  read_map: 'POST',
  read_metadata_fields: 'POST',
  read_note_connections: 'POST',
  read_page_export_issues: 'POST',
  read_project_context: 'POST',
  read_publication_theme: 'POST',
  read_publication_theme_package: 'POST',
  read_query_capabilities: 'POST',
  read_snippet: 'POST',
  read_snippet_usages: 'POST',
  read_storage_status: 'GET',
  read_sync_status: 'POST',
  read_tag_tidying: 'POST',
  relabel_paragraphs: 'POST',
  remove_property: 'POST',
  remove_tag: 'POST',
  rename_tag: 'POST',
  resolve_decision: 'POST',
  resolve_notes: 'POST',
  restore_history: 'POST',
  restore_snippet: 'POST',
  set_item_tags: 'POST',
  set_project_timezone: 'POST',
  set_start_page: 'POST',
  start_export: 'POST',
  start_export_preview: 'POST',
  suggest_tags: 'POST',
  sync_project: 'POST',
  update_dashboard: 'POST',
  update_item: 'POST',
  update_item_meta: 'POST',
  update_property_options: 'POST',
  update_publication_theme: 'POST',
  update_smart_folder: 'POST',
  update_snippet: 'POST',
  validate_publication_theme: 'POST',
  validate_query: 'POST',
} as const

export const ItemType = {
  PAGE: 'page',
  SMARTFOLDER: 'smart_folder',
  DASHBOARD: 'dashboard',
  GOAL: 'goal',
  SETTING: 'setting',
  PUBLICATION: 'publication',
  TASK: 'task',
  TAG: 'tag',
  LABEL: 'label',
  PROPERTY: 'property',
  SNIPPET: 'snippet',
  TEMPLATE: 'template',
  CONFLICT: 'conflict',
} as const

export const ItemState = {
  ACTIVE: 'active',
  ARCHIVED: 'archived',
} as const

export const FacetKind = {
  TAG: 'tag',
  LABEL: 'label',
  FIELD: 'field',
} as const

export const CoverGradient = {
  DAWN: 'dawn',
  SEA: 'sea',
  MEADOW: 'meadow',
  DUSK: 'dusk',
  BLOOM: 'bloom',
  GROVE: 'grove',
} as const

export const ViewKind = {
  LIST: 'list',
  CARDS: 'cards',
  TABLE: 'table',
  BOARD: 'board',
  CALENDAR: 'calendar',
  COUNT: 'count',
  MAP: 'map',
} as const

export const dashboardWidgetConstraints = [{"kind":"continue_writing","settings":[{"key":"noteId","schema":{"kind":"item","itemType":"page","optional":true}}]},{"kind":"links","settings":[{"key":"links","schema":{"kind":"links","maxLinks":50,"labelLength":120}}]},{"kind":"view","settings":[{"key":"tabs","schema":{"kind":"tabs","maxTabs":12,"titleLength":120}}]},{"kind":"tasks","settings":[{"key":"noteId","schema":{"kind":"item","itemType":"page","optional":true}},{"key":"count","schema":{"kind":"integer","min":1,"max":50}},{"key":"tabs","schema":{"kind":"tabs","maxTabs":12,"titleLength":120}}]},{"kind":"writing_activity","settings":[{"key":"days","schema":{"kind":"choice","options":[7,30,90,365]}}]},{"kind":"publications","settings":[{"key":"publicationIds","schema":{"kind":"items","itemType":"publication"}},{"key":"count","schema":{"kind":"integer","min":1,"max":50}}]},{"kind":"writing_stats","settings":[{"key":"stats","schema":{"kind":"choices","options":["words_today","streak","active_days","words_added","net_change","tasks_completed"]}},{"key":"days","schema":{"kind":"choice","options":[7,30,90,365]}}]},{"kind":"writing_rhythm","settings":[{"key":"days","schema":{"kind":"choice","options":[7,30,90,365]}}]},{"kind":"writing_goal","settings":[]},{"kind":"create_buttons","settings":[{"key":"templateIds","schema":{"kind":"items","itemType":"template"}}]},{"kind":"introduction","settings":[{"key":"description","schema":{"kind":"text","maxLength":10000}}]}] satisfies import('./types.js').WidgetConstraint[]
export const dashboardWidgetTitleLength = 80
export const dashboardDescriptionLength = 280
export const smartFolderTitleLength = 120
export const orderKeyLength = 256
export const assetImageWidths = [160, 320, 640, 1280] as const
