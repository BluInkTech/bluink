// Compile-only regressions. An unused @ts-expect-error makes the contract check fail.
import type { Api, PublicItem, TaskRecord, PublicationThemePatch, PublicationThemeToken, PublicationThemeWebControl, QueryDocument } from './generated/types.js'
import { rpcMethods, ItemType, ItemState, FacetKind, ViewKind } from './generated/runtime.js'
import { item, task, create_export, portableTheme } from './generated/wire.js'

const methods: { [K in keyof Api]: Api[K]['method'] } = rpcMethods
// @ts-expect-error Boards are views of kind board; kanban is gone.
const obsoleteKind: import('./generated/types.js').ViewKind = 'kanban'
const board: import('./generated/types.js').ViewKind = ViewKind.BOARD
const scopedPassages: Api['query_label_passages']['request'] = { label: 'source', query: { version: 1, clauses: [], sort: [] } }
// @ts-expect-error Reads take a query, never a pin scope.
const pinScope: Api['query_label_passages']['request'] = { label: 'source', pinScopeId: item.id }
// @ts-expect-error A folder has no layout; its dashboards show its notes.
const kindless: Api['create_smart_folder']['request'] = { title: 'Board', query: { version: 1, clauses: [], sort: [] }, layout: { kind: 'list' } }
// @ts-expect-error Nor does a change give it one.
const dashboardLayout: Api['update_smart_folder']['request'] = { id: item.id, version: item.version, layout: { kind: 'list' } }
// @ts-expect-error Views are gone; a folder has one layout.
const views: Api['create_view']['request'] = { folderId: item.id, title: 'Board', settings: { kind: 'board' } }
const layout: Api['list_smart_folders']['response'][number]['defaultDashboardId'] = item.id
const tabLayout: import('./generated/types.js').ViewSettings['kind'] = ViewKind.TABLE
// Making a folder makes its Overview, the dashboard it opens on.
const overview: Api['create_smart_folder']['response']['dashboard']['folderId'] = item.id
const reopened: Api['update_smart_folder']['request'] = { id: item.id, version: item.version, defaultDashboardId: null }
const folderCounts: Api['read_facet_counts']['request'] = { kind: FacetKind.TAG, query: { version: 1, clauses: [], sort: [] } }
const dashboard: Api['create_dashboard']['request'] = { folderId: item.id, title: 'Desk', description: 'Fridays.', widgets: [{ id: item.id, folderId: item.id, description: 'Still moving.', config: { kind: 'view', tabs: [{ id: item.id, title: 'Active', kind: 'board', board: {} }] } }], place: { kind: 'after', id: item.id } }
// @ts-expect-error A dashboard goes inside a smart folder.
const homeless: Api['create_dashboard']['request'] = { title: 'Desk' }
const inside: Api['list_dashboards']['response'][number]['folderId'] = item.id
const moved: Api['update_dashboard']['request'] = { id: item.id, version: item.version, folderId: item.id, place: { kind: 'last' } }
// @ts-expect-error A Notes section holds its own tabs, never a view's ID.
const viewSection: Api['create_dashboard']['request'] = { folderId: item.id, title: 'Desk', widgets: [{ id: item.id, config: { kind: 'view', viewId: item.id } }] }
// @ts-expect-error Dashboard widgets have neither a height nor a Home placement.
const placed: Api['update_dashboard']['request'] = { id: item.id, version: item.version, widgets: [{ id: item.id, home: {}, config: { kind: 'writing_goal' } }] }
const uncleared: Api['update_dashboard']['request'] = { id: item.id, version: item.version, description: null }
const cleared: Api['update_smart_folder']['request'] = { id: item.id, version: item.version, calendarField: null, place: { kind: 'first' } }
// @ts-expect-error The start page names its kind, a folder or a dashboard.
const missingStart: Api['set_start_page']['request'] = { page: { id: item.id } }
// @ts-expect-error A view is no start page.
const viewStart: Api['set_start_page']['request'] = { page: { kind: 'view', id: item.id } }
// @ts-expect-error The project context always carries a resolved start page.
const start: Api['read_project_context']['response']['startPage'] = null
const startFolder: Api['read_project_context']['response']['startPage'] = { kind: 'folder', id: item.id }
const made: Api['create_from_setup']['response']['dashboard']['widgets'] = []
// A setup over all notes makes no folder.
const folderless: Api['create_from_setup']['response']['folder'] = undefined
const page: PublicItem['meta']['type'] = ItemType.PAGE
const state: PublicItem['meta']['state'] = ItemState.ACTIVE
const facet: Api['read_facet_counts']['request']['kind'] = FacetKind.TAG
const renamed: Api['rename_tag']['response'] = { id: item.id, name: 'Weekly review' }
// @ts-expect-error Tag predicates name a tag by its ID, never by a key.
const tagKey: QueryDocument['clauses'][number]['predicate'] = { kind: 'tag', key: 'fiction' }

// @ts-expect-error The query is required.
const missingQuery: Api['query_items']['request'] = {}
const structuredQuery: QueryDocument = { version: 1, clauses: [{ polarity: 'excluded', predicate: { kind: 'field', field: 'priority', operator: 'gte', value: '3' } }], sort: [] }
// @ts-expect-error Structured validation does not accept raw query text.
const rawQuery: Api['validate_query']['request'] = { document: '#fiction' }
// @ts-expect-error Operators are typed choices, not query-language punctuation.
const invalidOperator: QueryDocument['clauses'][number]['predicate'] = { kind: 'field', field: 'priority', operator: '>=', value: '3' }
// @ts-expect-error UI identities do not belong in the executable condition.
const editorIdentity: QueryDocument['clauses'][number] = { polarity: 'required', predicate: { kind: 'tag', id: item.id }, id: 'editor-1' }
// @ts-expect-error Optional response tags are omitted, never null.
const nullTags: PublicItem = { ...item, tags: null }
// @ts-expect-error Timestamps are present on every saved item.
const missingTimestamps: PublicItem = { id: item.id, version: item.version, meta: {}, content: {} }
// @ts-expect-error Task dates are present and nullable, not optional.
const missingTaskDates: TaskRecord = { ...task, completedAt: undefined }
// @ts-expect-error Canonical revision is not the public optimistic-lock token.
const revision: Api['update_item_meta']['request'] = { id: item.id, revision: 'r', meta: {} }
// @ts-expect-error Version is mandatory even though it is removed before canonical persistence.
const missingVersion: Api['update_item']['request'] = { id: item.id, meta: {}, content: {} }
// @ts-expect-error Single notes cannot generate a multipage site.
const noteSite: Api['create_export']['request'] = { ...create_export, format: 'site' }
// @ts-expect-error Task operations are a discriminated union with required task IDs.
const taskChange: Api['mutate_note_task']['request'] = { noteId: item.id, version: item.version, change: { kind: 'complete' } }
// @ts-expect-error Facet counts are for tags or labels.
const invalidFacet: Api['read_facet_counts']['request'] = { kind: 'snippet' }
// @ts-expect-error Facet writes are label-only and take no kind.
const taggedFacet: Api['create_facet']['request'] = { kind: 'tag', key: 'example' }
const word: Api['create_export']['request'] = { source: { kind: 'publication', id: item.id }, format: 'docx', start: false }
// @ts-expect-error Unsupported formats are rejected.
const unsupported: Api['create_export']['request'] = { source: { kind: 'publication', id: item.id }, format: 'mobi', start: false }

const sparseTheme: PublicationThemePatch = { page: { marginTop: '1in', header: { showOnFirstPage: false } }, styles: { heading1: { fontSize: { ref: 'heading-size' } } } }
// @ts-expect-error Theme page overrides have known property names.
const misspelledMargin: PublicationThemePatch = { page: { margnTop: '1in' } }
// @ts-expect-error Named token types constrain literal values.
const invalidToken: PublicationThemeToken = { type: 'number', value: 'twelve' }
// @ts-expect-error Choice controls require choices.
const incompleteControl: PublicationThemeWebControl = { kind: 'choice', id: 'layout', label: 'Layout', default: 'wide' }
// @ts-expect-error Theme updates must carry the captured package revision.
const missingThemeRevision: Api['update_publication_theme']['request'] = { themeId: 'custom', definition: portableTheme }
// @ts-expect-error Cloning a theme requires a fresh display name and a revision.
const incompleteThemeClone: Api['duplicate_publication_theme']['request'] = { themeId: 'classic' }
// @ts-expect-error Draft previews must choose a supported production target.
const unsupportedThemePreview: Api['preview_publication_theme']['request'] = { themeId: 'classic', revision: 'r', definition: portableTheme, format: 'mobi', start: true }

void [methods, page, state, facet, missingQuery, nullTags, missingTimestamps, missingTaskDates, revision, missingVersion, noteSite, taskChange, invalidFacet, word, unsupported, sparseTheme, misspelledMargin, invalidToken, incompleteControl, missingThemeRevision, incompleteThemeClone, unsupportedThemePreview]
void [structuredQuery, rawQuery, invalidOperator, editorIdentity]
void [tabLayout, overview, reopened, folderCounts]
void [obsoleteKind, board, scopedPassages, pinScope, kindless, dashboardLayout, views, layout, dashboard, homeless, inside, moved, viewSection, placed, uncleared, cleared, missingStart, viewStart, start, startFolder, made, folderless]
