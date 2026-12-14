// SPDX-License-Identifier: MIT
// See backend/contracts/LICENSE.
// Generated from Rust; do not edit.
// Run npm run contracts:generate from the repository root.

export type AccessInput = { username: string, token: string, privateRepository: boolean, };
export type ActivityDay = { date: string, notesTouched: number, wordsAdded: number, wordsDeleted: number, netWordChange: number, editingEvents: number, tasksCompleted: number, };
export type AnalyticsRequest = { startDate?: string | null, endDate?: string | null, query?: QueryDocument | null, };
export type ApproveRequest = { jobId: string, hash: string, };
export type Approved = { trusted: boolean, };
export type ArchiveRequest = { id: string, version: string, };
export type ArchiveSnippetRequest = { id: string, revision: string, };
export type Archived = { id: string, version: string, };
export type CalendarBucket = { date: string, count: number, };
export type CalendarGranularity = "day" | "month" | "year";
export type CalendarRequest = { query?: QueryDocument | null, field: string, startDate: string, endDate: string, granularity: CalendarGranularity, };
export type CalendarResults = { buckets: Array<CalendarBucket>, };
export type Cancelled = { cancelled: boolean, };
export type ChangeBatch = { generation: string, domains: Array<ChangeDomain>,
/**
 * A reset invalidates every record in these domains, without enumerating IDs.
 */
reset: boolean, items: Array<ChangedItem>, };
export type ChangeCursor = { epoch: string,
/**
 * Decimal SQLite generation; strings preserve the entire integer range in JS.
 */
generation: string, };
export type ChangeDomain = "items" | "fields" | "decisions" | "history" | "activity" | "settings";
export type ChangeOperation = "upsert" | "delete";
export type ChangedItem = { id: string, operation: ChangeOperation, itemType?: ItemType, };
export type ChoiceAppearance = { color: ChoiceColor, };
export type ChoiceColor = "neutral" | "blue" | "green" | "amber" | "purple" | "rose" | "cyan";
export type CommitKind = "checkpoint" | "merge" | "restore";
export type Comparison = "match" | "gt" | "gte" | "lt" | "lte";
export type Condition = { polarity: Polarity, predicate: Predicate, };
export type ConditionDiagnostic = { path: string, code: string, message: string, start?: number, end?: number, };
export type ConfigureSync = { origin: string | null, create?: boolean, access?: AccessInput, };
export type ConnectedNote = { id: string, title: string, summary?: string,
/**
 * The note links to it, as last saved.
 */
linksTo: boolean,
/**
 * It links to the note.
 */
linksHere: boolean, };
export type CoverGradient = "dawn" | "sea" | "meadow" | "dusk" | "bloom" | "grove";
export type CreateDashboardRequest = {
/**
 * The active smart folder it goes inside.
 */
folderId: string, title: string, description?: string | null,
/**
 * Its widgets; none when absent.
 */
widgets?: Array<DashboardWidget> | null,
/**
 * Where it goes among the folder's dashboards; last when absent.
 */
place?: Placement | null, };
export type CreateFromSetupRequest = { setup: OpaqueJson, title: string, };
export type CreateItemRequest = { meta?: { [key in string]: OpaqueJson }, content?: { [key in string]: OpaqueJson }, tags?: Array<string>, };
export type CreatePropertyRequest = { key: string, valueType: MetadataFieldValueType, options?: Array<string>, };
export type CreatePublicationThemeRequest = { name: string, };
export type CreateSmartFolderRequest = { title: string,
/**
 * The folder's rules, without the active-page scope every folder has.
 */
query: QueryDocument, calendarField?: string | null, templateId?: string | null,
/**
 * Where it goes among smart folders; last when absent.
 */
place?: Placement | null, };
export type CreateSnippetRequest = { id: string, paragraph: ReferenceParagraph, };
export type CreateTagRequest = { name: string, };
export type CreateWritingGoalRequest = { scope: GoalScope, startDate: string, endDate: string, dailyWordTarget: number, totalWordTarget?: number,
/**
 * The smart folder a `folder` goal counts.
 */
folderId?: string, title?: string, };
export type DashboardAnalytics = { days: Array<ActivityDay>, trendStart: string, summary: DashboardSummary, };
export type DashboardDayDetails = { date: string, items: Array<DashboardDayItem>, };
export type DashboardDayItem = { id: string, title: string, wordsAdded: number, wordsDeleted: number, netWordChange: number, editingEvents: number, tasksCompleted: number, };
export type DashboardRecord = { id: string, version: string,
/**
 * An archived dashboard is shown as missing where a link names it.
 */
state: ItemState,
/**
 * The smart folder it is inside, which its widgets draw on unless they
 * name another.
 */
folderId: string, title: string,
/**
 * The dashboard's appearance (icon, colour, cover, summary) beside its title.
 */
meta: Metadata,
/**
 * Its place among its folder's dashboards.
 */
position: string,
/**
 * One line saying what the dashboard is for.
 */
description?: string, widgets: Array<DashboardWidget>, };
export type DashboardSummary = { activeDays: number, wordsAdded: number, wordsDeleted: number, netWordChange: number, editingEvents: number, tasksCompleted: number, currentStreak: number, bestStreak: number, };
export type DashboardWidget = { id: string,
/**
 * Replaces the type's name as the widget's heading.
 */
title?: string,
/**
 * A line under the heading.
 */
description?: string,
/**
 * The smart folder the widget draws on; the dashboard's when absent. A
 * folder archived or removed later shows as missing where it is used.
 */
folderId?: string, config: WidgetConfig, };
export type DayDetailsRequest = { date: string, query?: QueryDocument | null, };
export type DecisionFile = { path: string, content: OpaqueJson, };
export type DecisionPreview = { decision: PublicItem, currentTargets: Array<PublicItem>, currentFiles: Array<DecisionFile>, allowedSelections: Array<Selection>, expected: Expected, };
export type DecisionRequest = { id: string, };
export type DecisionWarning = { pageId: string, decisionIds: Array<string>, };
export type DecisionsRequest = { targetId?: string, };
export type DecisionsResult = { decisions: Array<PublicItem>, };
export type DeletePublicationThemeRequest = { themeId: string, revision: string, };
export type DeviceLabel = { id: string, name: string | null, number: number | null, };
export type DeviceLabels = { currentId: string, devices: Array<DeviceLabel>, };
export type DeviceLabelsRequest = { observed: Array<string>, };
export type DocumentPatch = { attrs?: { [key in string]: OpaqueJson }, order: Array<string>,
/**
 * Only new or changed complete top-level subtrees, keyed by editor block ID.
 */
blocks: { [key in string]: OpaqueJson }, };
export type DocumentQueryRequest = { document: QueryDocument, };
export type DocxTarget = { outsideLinks: OutsideLinks, };
export type DraftItem = { meta: Metadata, content: { [key in string]: OpaqueJson }, };
export type DuplicatePublicationThemeRequest = { themeId: string, revision: string, name: string, definition?: PublicationThemeDefinition, };
export type EditorDraft = { "kind": "replace", item: DraftItem, } | { "kind": "documentPatch", meta: Metadata,
/**
 * Complete resulting content fields other than `document`.
 */
content: { [key in string]: OpaqueJson }, document: DocumentPatch, };
export type EmptyRequest = Record<symbol, never>;
export type Expected = { decisionRevision: string,
/**
 * Complete preview read set, including unchanged dependency owners.
 */
targets: { [key in string]: string }, };
export type ExportRequest = PageExportInput<NoteSource, NoteFormat> | PageExportInput<LinkedSource, LinkedFormat> | PublicationExportInput;
export type FacetCount = {
/**
 * A label's key, a tag's ID or a field's key.
 */
key: string, count: number, };
export type FacetCountsRequest = { kind: FacetKind,
/**
 * The chosen labels by key, or the chosen tags by ID; fields are only
 * counted, by key.
 */
keys?: Array<string> | null, sourceType?: string | null,
/**
 * Counts only the active pages matching it, such as a smart folder's
 * rules, and carrying the chosen keys when both are given.
 */
query?: QueryDocument | null, };
export type FacetEntry = { key: string, usageCount: number, inferred: boolean, };
export type FacetKind = "tag" | "label" | "field";
export type FacetRequest = {
/**
 * The label's key.
 */
key: string, };
export type FactIssue = { blockId?: string, message: string, };
export type FieldSource = "registered" | "inferred" | "builtin";
export type FolderBuiltin = "all_notes";
export type FolderCreated = { folder: SmartFolderRecord, dashboard: DashboardRecord, };
export type GoalScope = "all_notes" | "folder";
export type HistoryChange = "added" | "changed" | "removed";
export type HistoryClientActivity = { accepted: boolean, };
export type HistoryClientActivityRequest = { clientId: string, visible: boolean, };
export type HistoryEntry = { id: string, message: string, createdAt: string, namedVersions: Array<NamedVersion>, kind: CommitKind,
/**
 * The UUID of the device that wrote the commit.
 */
device: string | null, };
export type HistoryItemChange = { id: string, title: string, change: HistoryChange, };
export type HistoryItemRequest = { commitId: string, itemId: string, };
export type HistoryPage = { entries: Array<HistoryEntry>, cursor: string | null, };
export type HistoryPreview = { commitId: string, itemId: string | null, expectedHead: string, expectedGeneration: string, changedItems: Array<HistoryItemChange>, changedAssets: number, changedSettings: boolean, changedThemes: number, archivedTasks: Array<string>, };
export type HistoryPreviewRequest = { commitId: string, itemId?: string, };
export type HistoryRequest = { itemId?: string, before?: string, limit?: number, };
export type HistoryRestoreRequest = { commitId: string, itemId?: string, expectedHead: string, expectedGeneration: string, };
export type HistoryStatus = { head: string | null, dirty: boolean, lastCheckpointAt: string | null, error: string | null, localOnly: boolean, };
export type HtmlTarget = { outsideLinks: OutsideLinks, };
export type ItemCover = { "kind": "gradient", name: CoverGradient, } | { "kind": "image", url: string, position: number, };
export type ItemIcon = { "kind": "symbol", name: string, } | { "kind": "emoji", value: string, } | { "kind": "image", url: string, };
export type ItemState = "active" | "archived";
export type ItemType = "page" | "smart_folder" | "dashboard" | "goal" | "setting" | "publication" | "task" | "tag" | "label" | "property" | "snippet" | "template" | "conflict";
export type JobId = { jobId: string, };
export type JobRequest = { jobId: string, };
export type JsonValue = number | string | boolean | Array<JsonValue> | { [key in string]: JsonValue } | null;
export type LinkAttributes = { href: string, };
export type LinkDepth = "direct" | "two-levels" | "reachable";
export type LinkResolution = "included" | "text_only" | "external" | "anchor";
export type LinkTarget = { kind: LinkTargetKind, id: string, };
export type LinkTargetKind = "folder" | "note" | "dashboard";
export type LinkedFormat = "pdf" | "docx" | "epub" | "site";
export type LinkedSource = { "kind": "linked-pages", id: string, depth: LinkDepth, };
export type MapEdge = { source: number, target: number, };
export type MapEdges = "links" | "none";
export type MapFacet = { key: string, name: string,
/**
 * The notes holding it.
 */
count: number, };
export type MapGroup = { role: MapGroupRole,
/**
 * The value's key: a tag's or a folder's ID, or a property's value;
 * empty for Other and None.
 */
key: string, name: string,
/**
 * The notes placed in this wedge.
 */
count: number,
/**
 * The notes holding the value, some of which a larger wedge took.
 */
holding: number,
/**
 * `count` over the map's notes, from 0 to 1.
 */
share: number, };
export type MapGroupBy = { kind: MapGroupKind,
/**
 * A property's key for `property`, such as `status` or `created`.
 */
key?: string, };
export type MapGroupKind = "tag" | "property" | "folder";
export type MapGroupRole = "value" | "other" | "none";
export type MapLink = { a: number, b: number,
/**
 * The notes holding both.
 */
together: number, };
export type MapMode = "notes" | "facets";
export type MapNote = { id: string, title: string,
/**
 * Its wedge, as an index into `groups`.
 */
group: number,
/**
 * 0 for the best-connected note of the map, then by degree, title and ID.
 */
rank: number,
/**
 * How many notes it is joined to.
 */
degree: number,
/**
 * Whether the search holds it.
 */
matches: boolean, };
export type MapResult = { "mode": "notes",
/**
 * Wedges by size, largest first, then Other and None.
 */
groups: Array<MapGroup>,
/**
 * The best-connected notes, by rank, at most the limit.
 */
notes: Array<MapNote>, edges: Array<MapEdge>,
/**
 * Every note in scope.
 */
total: number,
/**
 * Whether notes beyond the limit were left out.
 */
truncated: boolean,
/**
 * Whether edges beyond `EDGE_LIMIT` were left out.
 */
edgesTruncated: boolean, } | { "mode": "facets",
/**
 * The most used facets, most used first.
 */
facets: Array<MapFacet>,
/**
 * Facets used together, strongest first.
 */
links: Array<MapLink>,
/**
 * Every note in scope.
 */
total: number, };
export type MergeDraftRequest = { id: string, baseRevision: string, submissionId: string, device: string, draft: EditorDraft,
/**
 * What the editor holds at `base_revision`. A save against an older
 * revision is merged from this base, once it matches that revision's
 * recorded digests; SQLite keeps no old versions.
 */
base?: DraftItem, };
export type MergeDraftResult = { "kind": "ack", version: string, modifiedAt: string, conflictIds: Array<string>, submissionId: string, } | { "kind": "reconciled", item: PublicItem, conflictIds: Array<string>, submissionId: string, };
export type MergeReason = "same_name" | "plural" | "spelling" | "used_together";
export type MergeSuggestion = { from: TagUsage, into: TagUsage, reason: MergeReason,
/**
 * How many active notes have both tags.
 */
together: number, };
export type MergeTagsRequest = {
/**
 * The tag merged away and archived.
 */
from: string,
/**
 * The tag its notes keep.
 */
into: string, };
export type MergedTags = {
/**
 * The items, notes or templates, that had the merged tag.
 */
items: number,
/**
 * How many of them did not have the kept tag already.
 */
added: number, };
export type Metadata = { state?: ItemState, type?: ItemType, title?: string, summary?: string, image?: string, color?: string, icon?: ItemIcon, cover?: ItemCover, propertyKeys?: Array<string>, lang?: string, } & ({ [key in string]: unknown });
export type MetadataField = { key: string, revision?: string, valueType: MetadataFieldValueType, source: FieldSource, system?: boolean, options?: Array<string>,
/**
 * How chosen options look; options without an entry are automatic.
 */
optionAppearance?: { [key in string]: ChoiceAppearance }, };
export type MetadataFieldValueType = "text" | "url" | "email" | "tel" | "number" | "checkbox" | "date" | "dateTime" | "timestamp" | "select" | "multiSelect" | "language" | "color" | "image" | "rating" | "page";
export type MutateNoteTaskRequest = { noteId: string, change: TaskChange, };
export type NameDeviceRequest = { id: string, name: string, };
export type NamedVersion = { id: string, title: string, itemId: string | null, commitId: string, };
export type NamedVersionRequest = { requestId: string, title: string, itemId?: string, };
export type NoteConnections = {
/**
 * Its neighbours, by title: every note it links to, and the notes
 * linking to it up to `LINKED_FROM_LIMIT`.
 */
notes: Array<ConnectedNote>,
/**
 * How many notes link to it, sent or not.
 */
linkedFrom: number,
/**
 * Links among the neighbours, each `[from, to]` as indexes into `notes`.
 */
links: Array<[number, number]>,
/**
 * Notes to suggest linking, the strongest first.
 */
suggestions: Array<SuggestedNote>, };
export type NoteFormat = "pdf" | "docx" | "epub" | "html";
export type NoteReference = { id: string, title: string, };
export type NoteSource = { "kind": "note", id: string, };
export type OpaqueJson = unknown;
export type OutlineNode = { "kind": "page", pageId: string, children: Array<OutlineNode>, showInNavigation?: boolean, slug?: string | null, } | { "kind": "section", id: string, title: string, introPageId?: string | null, children: Array<OutlineNode>, } | { "kind": "collection", id: string, title: string,
/**
 * The smart folder whose current rules choose the pages, as a
 * dashboard section draws on its folder; `query` narrows within it.
 * The reference is soft: a folder archived later stops planning.
 */
folderId?: string, query: QueryDocument, showPagesInNavigation?: boolean, listingSlug?: string | null, pageSize?: number, feed?: boolean, archives?: boolean, };
export type OutsideLinks = "error" | "text-only";
export type PageExportInput<S, F> = { source: S, format: F, start: boolean, themeId: string, outsideLinks: OutsideLinks, profile: PdfProfile, };
export type PageIssuesRequest = { id: string, };
export type PagePlan = { pageId: string, pageRevision: string, title: string, format: PublicationFormat, profile: PdfProfile, outsideLinks: OutsideLinks, theme: ThemeSnapshot, assets: Array<PlannedAsset>, links: Array<PlannedLink>, snippets: Array<PlannedSnippet>, warnings: Array<DecisionWarning>, decisionsChecked: boolean, };
export type ParagraphKind = "paragraph";
export type PassageRecord = { itemId: string, blockId: string, revision: string, noteTitle: string, labels: Array<string>, text: string, fragment: { [key in string]: OpaqueJson }, truncated: boolean, };
export type PdfProfile = "default" | "accessible";
export type PdfTarget = { profile: PdfProfile, outsideLinks: OutsideLinks, };
export type Placement = { "kind": "first" } | { "kind": "last" } | { "kind": "after", id: string, };
export type Plan = { "kind": "page", "value": PagePlan } | { "kind": "publication", "value": PublicationPlan };
export type PlanIssue = { pageId: string, title: string, blockId?: string, message: string, };
export type PlannedAsset = { src: string, ownerId: string, filename: string, bytes: number, sha256: string,
/**
 * The image file's stamp when it was hashed.
 */
stamp?: string, };
export type PlannedCollection = { id: string, title: string, query: QueryDocument,
/**
 * Raw query membership before selection rules. Used to detect a stale
 * dynamic collection without repeating the complete Publication plan.
 */
resolvedIds: Array<string>, pageIds: Array<string>, listingSlug?: string, pageSize: number, feed: boolean, archives: boolean, };
export type PlannedLink = { pageId: string, blockId?: string, href: string, resolution: LinkResolution, targetId?: string, destination?: string, };
export type PlannedListing = { route: string, basePath: string, title: string, collectionId: string, pageIds: Array<string>, pageNumber: number, totalPages: number, };
export type PlannedPage = { id: string, revision: string, title: string, route: string, publishedOn?: string,
/**
 * Tag IDs; the plan's `tags` name them.
 */
tags: Array<string>, depth: number, excludedBlockIds: Array<string>, parentId?: string, };
export type PlannedSnippet = { id: string, revision: string, paragraph: JsonValue, };
export type PlannedStructureNode = { "kind": "page", pageId: string, showInNavigation: boolean, slug?: string, children: Array<PlannedStructureNode>, } | { "kind": "section", id: string, title: string, introPageId?: string, children: Array<PlannedStructureNode>, } | { "kind": "collection", id: string, title: string, pageIds: Array<string>, showPagesInNavigation: boolean, listingSlug?: string, pageSize: number, feed: boolean, archives: boolean, };
export type PlannedTag = { id: string, name: string, slug: string, };
export type Polarity = "required" | "excluded";
export type Predicate = { "kind": "text", value: string, mode: TextMode, } | { "kind": "tag", id: string, } | { "kind": "label", key: string, } | { "kind": "field", field: string, operator: Comparison, value: string, } | { "kind": "has", field: string, } | { "kind": "is", value: StatePredicate, };
export type PreviewPublicationThemeRequest = { themeId: string, revision: string, definition: PublicationThemeDefinition, format: PublicationFormat, start: boolean, };
export type PreviewUrl = { url: string, };
export type Progress = { checked: number, discovered: number, };
export type ProjectContext = { projectId: string,
/**
 * The built-in smart folder holding every note.
 */
allNotesId: string,
/**
 * The page `/` opens: the chosen start page while it is active,
 * otherwise All notes' first dashboard, or All notes when it has none.
 */
startPage: StartPage,
/**
 * The IANA time zone that decides which day a change counts for.
 */
timezone: string, };
export type PublicItem = { id: string, version: string, createdAt: string, modifiedAt: string, meta: Metadata, content: { [key in string]: OpaqueJson },
/**
 * The item's tags, by tag ID, sorted; absent when it has none.
 */
tags?: Array<string>, preview?: string, previewImage?: string,
/**
 * A result card's active tasks; absent for full reads and pages without tasks.
 */
tasks?: TaskCounts, };
export type PublicationContent = { kind: PublicationKind, selectedOutput: PublicationOutput, rootPageId: string, outline: Array<OutlineNode>, selectionRules: Array<SelectionRule>, themeId: string, themeOverrides?: PublicationThemeOverrides, themeOptions?: { [key in string]: ThemeOptionValue }, targets: PublicationTargets,
/**
 * The name the generated file is saved under, without its extension.
 * Absent, it follows the title.
 */
fileName?: string, };
export type PublicationExportInput = { source: PublicationSource, format: PublicationFormat, start: boolean, };
export type PublicationFormat = "pdf" | "docx" | "epub" | "html" | "site";
export type PublicationKind = "publication";
export type PublicationOutput = "pdf" | "docx" | "epub" | "html" | "site";
export type PublicationPlan = { sourceKind: PublicationSourceKind, publicationId: string, publicationRevision: string, title: string, format: PublicationFormat, themeId: string, theme: ThemeSnapshot, rootPageId: string, structure: Array<PlannedStructureNode>, pages: Array<PlannedPage>,
/**
 * The tags on planned pages, with the names and addresses output uses.
 */
tags: Array<PlannedTag>, collections: Array<PlannedCollection>, listings: Array<PlannedListing>, assets: Array<PlannedAsset>, links: Array<PlannedLink>, snippets: Array<PlannedSnippet>, selectionRules: Array<SelectionRule>, targets: PublicationTargets,
/**
 * A linked-pages plan resolves its links, images and snippets when
 * generation reads its pages; until then this is true and they are empty.
 */
unresolved?: boolean,
/**
 * Problems that stop this export, listed together so the writer can fix
 * them all; a plan with issues does not generate.
 */
issues?: Array<PlanIssue>,
/**
 * Non-blocking decisions on included content. Export uses its currently
 * accepted provisional form, never the alternatives embedded in a decision.
 */
warnings: Array<DecisionWarning>, decisionsChecked: boolean, };
export type PublicationSource = { "kind": "publication", id: string,
/**
 * Its unsaved content, checked in place of the saved one.
 */
draft?: PublicationContent, };
export type PublicationSourceKind = "publication" | "linked_pages";
export type PublicationTargets = { pdf: PdfTarget, docx: DocxTarget, epub: HtmlTarget, html: HtmlTarget, site: SiteTarget, };
export type PublicationThemeAlignment = "start" | "center" | "end" | "justify";
export type PublicationThemeAsset = { path: string, bytes: number, sha256: string, };
export type PublicationThemeBorderSides = "all" | "start";
export type PublicationThemeCaptionPosition = "before" | "after";
export type PublicationThemeChapterStart = "continuous" | "next-page";
export type PublicationThemeColors = { ink: PublicationThemeValue<string>, muted: PublicationThemeValue<string>, link: PublicationThemeValue<string>, accent: PublicationThemeValue<string>, surface: PublicationThemeValue<string>, paper: PublicationThemeValue<string>,
/**
 * The intents a box can carry, each drawn in its own colour.
 */
note: PublicationThemeValue<string>, tip: PublicationThemeValue<string>, important: PublicationThemeValue<string>, warning: PublicationThemeValue<string>, caution: PublicationThemeValue<string>, };
export type PublicationThemeColorsPatch = { ink?: PublicationThemeValue<string>, muted?: PublicationThemeValue<string>, link?: PublicationThemeValue<string>, accent?: PublicationThemeValue<string>, surface?: PublicationThemeValue<string>, paper?: PublicationThemeValue<string>, note?: PublicationThemeValue<string>, tip?: PublicationThemeValue<string>, important?: PublicationThemeValue<string>, warning?: PublicationThemeValue<string>, caution?: PublicationThemeValue<string>, };
export type PublicationThemeDefinition = { schemaVersion: number, id: string, version: string, name: string, tokens: { [key in string]: PublicationThemeToken }, root: PublicationThemeRoot, colors: PublicationThemeColors, styles: { [key in PublicationThemeRole]?: PublicationThemeStyle }, page: PublicationThemePage, targets: { [key in string]: PublicationThemePatch }, web: PublicationThemeWeb, };
export type PublicationThemeDeleted = { deleted: boolean, };
export type PublicationThemeLength = string;
export type PublicationThemeOrientation = "portrait" | "landscape";
export type PublicationThemeOverrides = { shared: PublicationThemePatch, targets: { [key in string]: PublicationThemePatch }, };
export type PublicationThemePage = { width: PublicationThemeValue<PublicationThemeLength>, height: PublicationThemeValue<PublicationThemeLength>, orientation: PublicationThemeOrientation, marginTop: PublicationThemeValue<PublicationThemeLength>, marginRight: PublicationThemeValue<PublicationThemeLength>, marginBottom: PublicationThemeValue<PublicationThemeLength>, marginLeft: PublicationThemeValue<PublicationThemeLength>, headerDistance: PublicationThemeValue<PublicationThemeLength>, footerDistance: PublicationThemeValue<PublicationThemeLength>, chapterStart: PublicationThemeChapterStart, referencesAt: PublicationThemeReferencesAt,
/**
 * The heading above a reference list.
 */
referencesHeading: string, header: PublicationThemeRunningLine, footer: PublicationThemeRunningLine, measureCharacters: number, };
export type PublicationThemePagePatch = { width?: PublicationThemeValue<PublicationThemeLength>, height?: PublicationThemeValue<PublicationThemeLength>, orientation?: PublicationThemeOrientation, marginTop?: PublicationThemeValue<PublicationThemeLength>, marginRight?: PublicationThemeValue<PublicationThemeLength>, marginBottom?: PublicationThemeValue<PublicationThemeLength>, marginLeft?: PublicationThemeValue<PublicationThemeLength>, headerDistance?: PublicationThemeValue<PublicationThemeLength>, footerDistance?: PublicationThemeValue<PublicationThemeLength>, chapterStart?: PublicationThemeChapterStart, referencesAt?: PublicationThemeReferencesAt, referencesHeading?: string, header?: PublicationThemeRunningLinePatch, footer?: PublicationThemeRunningLinePatch, measureCharacters?: number, };
export type PublicationThemePatch = { tokens?: { [key in string]: PublicationThemeToken }, root?: PublicationThemeRoot, colors?: PublicationThemeColorsPatch, styles?: { [key in PublicationThemeRole]?: PublicationThemeStyle }, page?: PublicationThemePagePatch, };
export type PublicationThemeRecord = { summary: PublicationThemeSummary, definition: PublicationThemeDefinition, assets: Array<PublicationThemeAsset>, };
export type PublicationThemeReference = { ref: string, };
export type PublicationThemeReferencesAt = "chapter" | "book";
export type PublicationThemeRole = "body" | "heading1" | "heading2" | "heading3" | "heading4" | "heading5" | "heading6" | "link" | "quote" | "code" | "inlineCode" | "list" | "table" | "tableHeader" | "tableCell" | "caption" | "footnote" | "embed" | "rule" | "attribution" | "box" | "boxHeading" | "boxNote" | "boxTip" | "boxImportant" | "boxWarning" | "boxCaution";
export type PublicationThemeRoot = { fontSize: PublicationThemeValue<PublicationThemeLength>, };
export type PublicationThemeRunningLine = { left: Array<PublicationThemeRunningPart>, center: Array<PublicationThemeRunningPart>, right: Array<PublicationThemeRunningPart>, showOnFirstPage: boolean, };
export type PublicationThemeRunningLinePatch = { left?: Array<PublicationThemeRunningPart>, center?: Array<PublicationThemeRunningPart>, right?: Array<PublicationThemeRunningPart>, showOnFirstPage?: boolean, };
export type PublicationThemeRunningPart = { "kind": "text", "text": string } | { "kind": "documentTitle" } | { "kind": "chapterTitle" } | { "kind": "pageNumber" } | { "kind": "pageCount" };
export type PublicationThemeStroke = "solid" | "dashed" | "dotted";
export type PublicationThemeStyle = { fontFamily?: PublicationThemeValue<string>, fontSize?: PublicationThemeValue<PublicationThemeLength>, fontWeight?: PublicationThemeWeight, italic?: boolean, lineHeight?: PublicationThemeValue<number>, color?: PublicationThemeValue<string>, background?: PublicationThemeValue<string>, spaceBefore?: PublicationThemeValue<PublicationThemeLength>, spaceAfter?: PublicationThemeValue<PublicationThemeLength>, indent?: PublicationThemeValue<PublicationThemeLength>, padding?: PublicationThemeValue<PublicationThemeLength>, borderWidth?: PublicationThemeValue<PublicationThemeLength>, borderColor?: PublicationThemeValue<string>, borderStyle?: PublicationThemeStroke, borderSides?: PublicationThemeBorderSides, alignment?: PublicationThemeAlignment, keepWithNext?: boolean, keepTogether?: boolean, captionPosition?: PublicationThemeCaptionPosition, };
export type PublicationThemeSummary = { id: string, name: string, version: string, origin: ThemeOrigin, revision: string, usages: Array<PublicationThemeUsage>, };
export type PublicationThemeToken = { "type": "color", "value": PublicationThemeValue<string> } | { "type": "length", "value": PublicationThemeValue<PublicationThemeLength> } | { "type": "font", "value": PublicationThemeValue<string> } | { "type": "number", "value": PublicationThemeValue<number> };
export type PublicationThemeUsage = { id: string, title: string, archived: boolean, };
export type PublicationThemeValidation = { resolved: { [key in string]: ResolvedPublicationTheme }, executionSha256: string, };
export type PublicationThemeValue<T> = T | PublicationThemeReference;
export type PublicationThemeWeb = { html?: string, site?: string, siteRoles?: { [key in string]: string }, controls?: Array<PublicationThemeWebControl>, };
export type PublicationThemeWebControl = { "kind": "toggle", id: string, label: string, default: boolean, } | { "kind": "choice", id: string, label: string, default: string, choices: Array<string>, };
export type PublicationThemeWeight = "regular" | "bold";
export type QueryCapabilities = { version: number, fields: Array<QueryFieldCapability>, textModes: Array<TextMode>, states: Array<StatePredicate>, };
export type QueryDocument = { version: number, clauses: Array<Condition>, sort: Array<QuerySort>, };
export type QueryFieldCapability = { key: string, valueType: MetadataFieldValueType, operators: Array<Comparison>, options: Array<string>, canTestPresence: boolean, canSort: boolean, referencesItems: boolean, relativeValues: Array<string>, };
export type QueryItemsRequest = { query: QueryDocument, options?: ReadOptions, limit?: number | null, offset?: number | null, };
export type QueryItemsResult = { items: Array<PublicItem>, count: number, };
export type QueryPassagesRequest = { label: string, query?: QueryDocument | null, limit?: number | null, offset?: number | null, };
export type QuerySnippetsRequest = { query?: string | null, limit?: number | null, offset?: number | null, };
export type QuerySort = { field: string, direction: SortDirection, };
export type QueryTasksRequest = { query?: QueryDocument | null, noteId?: string | null,
/**
 * Conditions on the tasks themselves, applied after the page scope.
 */
taskQuery?: QueryDocument | null, status: TaskStatus, limit?: number | null, offset?: number | null, };
export type QueryValidation = { valid: boolean, diagnostics: Array<ConditionDiagnostic>, };
export type ReadChangesRequest = { cursor?: ChangeCursor, };
export type ReadChangesResult = { cursor: ChangeCursor, reset: boolean, batches: Array<ChangeBatch>, hasMore: boolean, };
export type ReadDashboardRequest = { id: string, };
export type ReadItemRequest = { id: string, options?: ReadOptions, };
export type ReadItemsRequest = { ids: Array<string>, options?: ReadOptions, };
export type ReadMapRequest = {
/**
 * The notes mapped, as every scoped read takes them: the folder's notes
 * query with the view's and the location's conditions. Every active
 * note without one.
 */
query?: QueryDocument | null,
/**
 * The search: notes it does not hold are sent with `matches: false`.
 */
search?: QueryDocument | null, groupBy: MapGroupBy,
/**
 * Page links when absent.
 */
edges?: MapEdges | null, mode: MapMode,
/**
 * The most notes sent, from 1 to 5,000 (the default).
 */
limit?: number | null, };
export type ReadNoteConnectionsRequest = { noteId: string, };
export type ReadOptions = { content?: boolean | null, };
export type ReadPublicationThemePackageRequest = { themeId: string, };
export type ReadRequest = { jobId: string, includePlan?: boolean, };
export type ReadSnippetRequest = { id: string, };
export type ReadThemeRequest = { themeId: string, format: string, overrides?: PublicationThemeOverrides | null, };
export type RecoveryRef = { name: string, commit: string, };
export type ReferenceMark = { type: ReferenceMarkKind, attrs?: LinkAttributes, };
export type ReferenceMarkKind = "strong" | "emphasis" | "underline" | "strike" | "code" | "link" | "superscript" | "subscript";
export type ReferenceParagraph = { type: ParagraphKind, content?: Array<ReferenceText>, };
export type ReferenceText = { type: TextKind, text: string, marks?: Array<ReferenceMark>, };
export type RelabelRequest = {
/**
 * The label taken off every paragraph that carries it, and archived.
 */
from: string,
/**
 * The label those paragraphs get in its place; none removes it.
 */
into?: string | null, };
export type Relabelled = { items: number, };
export type RemovePropertyRequest = { key: string, };
export type RemoveTagRequest = { id: string, };
export type Removed = { removed: boolean, };
export type RenameTagRequest = { id: string, name: string, };
export type ResolveDecisionRequest = { id: string, expected: Expected, selection: Selection, };
export type ResolveDecisionResult = { decision: PublicItem, items: Array<PublicItem>, deletedIds: Array<string>, };
export type ResolveNotesRequest = { query: QueryDocument, ids: Array<string>, limit?: number | null, };
export type ResolvedPublicationTheme = { rootFontSizePt: number, colors: { [key in string]: string }, styles: { [key in PublicationThemeRole]?: ResolvedPublicationThemeStyle }, page: ResolvedPublicationThemePage, fonts: Array<string>, };
export type ResolvedPublicationThemePage = { widthPt: number, heightPt: number, marginTopPt: number, marginRightPt: number, marginBottomPt: number, marginLeftPt: number, headerDistancePt: number, footerDistancePt: number, chapterStart: PublicationThemeChapterStart, referencesAt: PublicationThemeReferencesAt, referencesHeading: string, header: PublicationThemeRunningLine, footer: PublicationThemeRunningLine, measureCharacters: number, };
export type ResolvedPublicationThemeStyle = { fontFamily: string, fontSizePt: number, fontWeight: PublicationThemeWeight, italic: boolean, lineHeight: number, color: string, background: string | null, spaceBeforePt: number, spaceAfterPt: number, indentPt: number, paddingPt: number, borderWidthPt: number, borderColor: string, borderStyle: PublicationThemeStroke, borderSides: PublicationThemeBorderSides, alignment: PublicationThemeAlignment, keepWithNext: boolean, keepTogether: boolean, captionPosition: PublicationThemeCaptionPosition | null, };
export type ResultPage<T> = { items: Array<T>, count: number, };
export type RpcFailure = { error: string, diagnostics: Array<ConditionDiagnostic>, code?: RpcFailureCode, };
export type RpcFailureCode = "stale_decision" | "project_busy";
export type SectionTab = { id: string, title: string,
/**
 * Conditions narrowing the folder's.
 */
query?: QueryDocument,
/**
 * A date property each note shown can be marked reviewed in, with
 * today's date, as a review of notes not looked at lately does.
 */
reviewField?: string, } & ({ "kind": "list",
/**
 * How many notes the list shows on a dashboard, such as the five
 * most recently changed; 20 when absent.
 */
count?: number, } | { "kind": "cards", cards?: OpaqueJson, } | { "kind": "table", table?: ViewTablePresentation, } | { "kind": "board", board?: ViewBoardPresentation,
/**
 * The design of the cards in its lanes.
 */
cards?: OpaqueJson, } | { "kind": "calendar",
/**
 * The date property notes are placed by, such as `meta.due_date`.
 */
field: string, } | { "kind": "count", } | { "kind": "map", groupBy: MapGroupBy, edges: MapEdges, mode: MapMode, });
export type Selection = "provisional" | "first" | "second" | "both";
export type SelectionEffect = "include" | "exclude";
export type SelectionMatcher = { kind: SelectionMatcherKind, value: string, };
export type SelectionMatcherKind = "block_type" | "block_label" | "page_tag";
export type SelectionRule = { id: string, effect: SelectionEffect, target: SelectionTarget, matcher: SelectionMatcher, };
export type SelectionTarget = "page" | "block" | "section";
export type SetItemTagsRequest = { id: string, tags: Array<string>, };
export type SetItemTagsResult = { id: string, tags: Array<string>, };
export type SetProjectTimezoneRequest = {
/**
 * An IANA time zone name, such as Europe/London.
 */
timezone: string, };
export type SetStartPageRequest = {
/**
 * An active smart folder or dashboard.
 */
page: StartPage, };
export type SettingSchema = { "kind": "integer", min: number, max: number, } | { "kind": "choice", options: Array<OpaqueJson>, } | { "kind": "choices", options: Array<OpaqueJson>, } | { "kind": "text", maxLength: number, } | { "kind": "item", itemType: ItemType, optional: boolean, } | { "kind": "items", itemType: ItemType, } | { "kind": "tabs", maxTabs: number, titleLength: number, } | { "kind": "links", maxLinks: number, labelLength: number, };
export type SetupCreated = { folder?: SmartFolderRecord, dashboard: DashboardRecord, };
export type SiteLayout = "documentation" | "website";
export type SiteTarget = { layout: SiteLayout, outsideLinks: OutsideLinks, baseUrl?: string,
/**
 * Also typeset the whole Publication as one PDF, linked from the home page.
 */
pdfDownload?: boolean, };
export type SmartFolderContent = {
/**
 * The folder's rules. Notes are implied: callers add the active-page scope.
 */
query: QueryDocument,
/**
 * Its place among smart folders (see `position`).
 */
position: string,
/**
 * The dashboard the folder opens on, one inside it. The reference is
 * soft: while that dashboard is archived or elsewhere, the folder's
 * first dashboard by place is its default (see `resolve_default`).
 */
defaultDashboardId?: string,
/**
 * The date property its calendar browses by, such as `meta.due_date`.
 */
calendarField?: string,
/**
 * The template a new note made in the folder starts from. The reference
 * is soft: a template archived later is skipped where it is used.
 */
templateId?: string,
/**
 * Only on All notes.
 */
builtin?: FolderBuiltin, };
export type SmartFolderRecord = { id: string, version: string, title: string,
/**
 * The folder's appearance (icon, colour, cover, summary) beside its title.
 */
meta: Metadata,
/**
 * The folder's rules; empty on All notes.
 */
query: QueryDocument, position: string,
/**
 * The dashboard it opens on: the one it names while that is an active
 * dashboard inside it, otherwise its first by place; absent when it has
 * none.
 */
defaultDashboardId?: string, calendarField?: string, templateId?: string, builtin?: FolderBuiltin, };
export type SnippetHit = { usageCount: number, format: string, formatVersion: number, id: string, state: SnippetState, revision: string, createdAt: string, modifiedAt: string, paragraph: ReferenceParagraph, };
export type SnippetOccurrence = { kind: SnippetOccurrenceKind, blockId?: string, };
export type SnippetOccurrenceKind = "citation" | "embed";
export type SnippetRecord = { format: string, formatVersion: number, id: string, state: SnippetState, revision: string, createdAt: string, modifiedAt: string, paragraph: ReferenceParagraph, };
export type SnippetResults = { items: Array<SnippetHit>, count: number, };
export type SnippetState = "active" | "archived";
export type SnippetUsage = { noteId: string, noteTitle: string,
/**
 * The note is archived: it still holds the snippet, so it can be restored whole.
 */
archived: boolean, revision: string, occurrences: Array<SnippetOccurrence>, };
export type SortDirection = "asc" | "desc";
export type StartPage = { kind: StartPageKind, id: string, };
export type StartPageKind = "folder" | "dashboard";
export type State = "planning" | "prepared" | "awaiting_theme_approval" | "queued" | "rendering" | "ready" | "failed" | "cancelled";
export type StatePredicate = "archived";
export type Status = { state: State, phase: string,
/**
 * Pages checked so far while a linked-pages export is planned.
 */
progress?: Progress, format: PublicationFormat, plan?: Plan, summary?: Summary, themeTrust?: ThemeTrust, themePreview?: ThemePreviewSummary, artifactUrl?: string, bundleUrl?: string, previewUrl?: string, error?: string, };
export type StorageStatus = { projectId: string, schemaVersion: number, generation: string, itemCount: number, pendingCheckpointPaths: number, };
export type SuggestTagsRequest = { noteId: string,
/**
 * At most this many tags, 1 to 20; 5 without one.
 */
limit?: number | null, };
export type SuggestedNote = { id: string, title: string, summary?: string,
/**
 * How many of the note's neighbours link to it.
 */
neighbours: number,
/**
 * How many notes in all link to it.
 */
linkedFrom: number, };
export type SuggestedTag = { id: string, name: string,
/**
 * How strongly the similar notes point at the tag, from 0 to 1.
 */
score: number,
/**
 * How many of the similar notes have it.
 */
notes: number, };
export type Summary = { title: string, pages: number, collections: number, assets: number, links: number, };
export type SyncStatus = { origin: string | null, state: string, phase: string | null, error: string | null, head: string | null, lastSyncedHead: string | null, lastCheckpointAt: string | null, lastExchangeAt: string | null, decisions: number, recoveryRefs: Array<RecoveryRef>, remoteHead: string | null, };
export type Tag = { id: string, name: string, };
export type TagEntry = { id: string, name: string | null, usageCount: number, inferred: boolean, };
export type TagTidying = { merges: Array<MergeSuggestion>, mergesTotal: number, usedOnce: Array<UsedOnce>, usedOnceTotal: number, onNearlyEverything: Array<TagUsage>,
/**
 * The active notes the shares are of.
 */
notes: number, };
export type TagUsage = { id: string, name: string, count: number, };
export type TaskChange = { "kind": "create", text: string, } | { "kind": "edit", taskId: string, revision: string, text: string, notes?: string, checklist?: Array<TaskChecklistItem>, } | { "kind": "complete", taskId: string, revision: string, } | { "kind": "reopen", taskId: string, revision: string, } | { "kind": "delete", taskId: string, revision: string, } | { "kind": "restore", taskId: string, revision: string, } | { "kind": "move", taskId: string, revision: string, toNoteId: string, };
export type TaskChecklistItem = { id: string, text: string, done: boolean, };
export type TaskCounts = { open: number, total: number, };
export type TaskRecord = { noteId: string, taskId: string, revision: string, noteTitle: string, text: string, createdAt: string, completedAt: string | null,
/**
 * The task's own note, in plain text.
 */
notes?: string,
/**
 * The steps that make up the task, each done or not.
 */
checklist?: Array<TaskChecklistItem>, dueDate: string | null, modifiedAt: string,
/**
 * The task's own property values, such as a context or a start date.
 */
properties: { [key in string]: OpaqueJson }, };
export type TaskStatus = "open" | "completed";
export type TaskTab = { id: string, title: string, status: TaskStatus,
/**
 * Conditions on the tasks themselves, such as a context or a start date.
 */
query?: QueryDocument, } & ({ "kind": "list", } | { "kind": "board", groupBy: string, } | { "kind": "calendar", });
export type TextKind = "text";
export type TextMode = "terms" | "phrase";
export type ThemeOptionValue = boolean | string;
export type ThemeOrigin = "builtin" | "project";
export type ThemePreviewSummary = { themeId: string, revision: string, draftSha256: string, };
export type ThemeSnapshot = { id: string, version: string, name: string, origin: ThemeOrigin, sha256: string, executionSha256: string, format: PublicationFormat, definition: PublicationThemeDefinition, overrides: PublicationThemeOverrides, resolved: ResolvedPublicationTheme, options: { [key in string]: ThemeOptionValue }, requiresTrust: boolean, };
export type ThemeTrust = { hash: string, trusted: boolean, root: string, };
export type UpdateDashboardRequest = { id: string, version: string, folderId?: string, title?: string, description?: string | null, widgets?: Array<DashboardWidget>, place?: Placement, };
export type UpdateItemMetaRequest = { id: string, version: string, meta: { [key in string]: OpaqueJson }, options?: ReadOptions, };
export type UpdateItemRequest = { id: string, version: string, meta: { [key in string]: OpaqueJson }, content: { [key in string]: OpaqueJson }, };
export type UpdatePropertyOptionsRequest = { key: string, valueType: MetadataFieldValueType,
/**
 * Options to add; existing ones are kept.
 */
options?: Array<string>,
/**
 * When given, replaces how every option looks; options left out are automatic.
 */
optionAppearance?: { [key in string]: ChoiceAppearance },
/**
 * Complete authored order, including any options added in this request.
 */
optionOrder?: Array<string>,
/**
 * Required when reordering to avoid overwriting another editor's changes.
 */
expectedRevision?: string, };
export type UpdatePublicationThemeRequest = { themeId: string, revision: string, definition: PublicationThemeDefinition, };
export type UpdateSmartFolderRequest = { id: string, version: string, title?: string, query?: QueryDocument,
/**
 * An active dashboard inside the folder.
 */
defaultDashboardId?: string | null, calendarField?: string | null, templateId?: string | null, place?: Placement, };
export type UpdateSnippetRequest = { id: string, revision: string, paragraph: ReferenceParagraph, };
export type Uploaded = { src: string, filename: string, contentType: string, originalSize: number, size: number, };
export type UsedOnce = { tag: TagUsage, note: NoteReference, };
export type ViewBoardColumn = { id: string, hidden?: boolean, };
export type ViewBoardPresentation = { groupBy?: string, columns?: Array<ViewBoardColumn>, };
export type ViewKind = "list" | "cards" | "table" | "board" | "calendar" | "count" | "map";
export type ViewSettings = { "kind": "list",
/**
 * How many notes the list shows on a dashboard, such as the five
 * most recently changed; 20 when absent.
 */
count?: number, } | { "kind": "cards", cards?: OpaqueJson, } | { "kind": "table", table?: ViewTablePresentation, } | { "kind": "board", board?: ViewBoardPresentation,
/**
 * The design of the cards in its lanes.
 */
cards?: OpaqueJson, } | { "kind": "calendar",
/**
 * The date property notes are placed by, such as `meta.due_date`.
 */
field: string, } | { "kind": "count", } | { "kind": "map", groupBy: MapGroupBy, edges: MapEdges, mode: MapMode, };
export type ViewTableColumn = { field: string, label?: string, hidden?: boolean, width?: number, };
export type ViewTablePresentation = { columns?: Array<ViewTableColumn>,
/**
 * The choice property whose values group the rows, each group under a heading.
 */
groupBy?: string, };
export type WidgetConfig = { "kind": "continue_writing", noteId: string | null, } | { "kind": "links", links: Array<WidgetLink>, } | { "kind": "view", tabs: Array<SectionTab>, } | { "kind": "tasks",
/**
 * Only this page's tasks, with a field to add more, such as an inbox.
 */
noteId?: string,
/**
 * How many tasks a list shows on a dashboard.
 */
count: number, tabs: Array<TaskTab>, } | { "kind": "writing_activity", days: number, } | { "kind": "publications", publicationIds: Array<string>, count: number, } | { "kind": "introduction", description: string, } | { "kind": "writing_stats", stats: Array<WritingStat>, days: number, } | { "kind": "writing_goal", } | { "kind": "create_buttons", templateIds: Array<string>, } | { "kind": "writing_rhythm", days: number, };
export type WidgetConstraint = { kind: string, settings: Array<WidgetSettingConstraint>, };
export type WidgetLink = { target: LinkTarget, label?: string, };
export type WidgetSettingConstraint = { key: string, schema: SettingSchema, };
export type WritingGoalContent = { kind: WritingGoalKind, scope: GoalScope,
/**
 * The smart folder a `folder` goal counts, with its query as captured.
 */
folderId?: string, query?: QueryDocument, startDate: string, endDate: string, dailyWordTarget: number, totalWordTarget?: number, };
export type WritingGoalKind = "writing_challenge";
export type WritingStat = "words_today" | "streak" | "active_days" | "words_added" | "net_change" | "tasks_completed";

export type Api = {
  approve_export_theme: { method: 'POST'; request: ApproveRequest; response: Approved }
  archive_dashboard: { method: 'POST'; request: ArchiveRequest; response: Archived }
  archive_smart_folder: { method: 'POST'; request: ArchiveRequest; response: Archived }
  archive_snippet: { method: 'POST'; request: ArchiveSnippetRequest; response: SnippetRecord }
  cancel_export: { method: 'POST'; request: JobRequest; response: Cancelled }
  checkpoint_history: { method: 'POST'; request: EmptyRequest; response: HistoryStatus }
  configure_sync: { method: 'POST'; request: ConfigureSync; response: SyncStatus }
  create_dashboard: { method: 'POST'; request: CreateDashboardRequest; response: DashboardRecord }
  create_export: { method: 'POST'; request: ExportRequest; response: JobId }
  create_facet: { method: 'POST'; request: FacetRequest; response: FacetEntry }
  create_from_setup: { method: 'POST'; request: CreateFromSetupRequest; response: SetupCreated }
  create_item: { method: 'POST'; request: CreateItemRequest; response: PublicItem }
  create_named_version: { method: 'POST'; request: NamedVersionRequest; response: NamedVersion }
  create_property: { method: 'POST'; request: CreatePropertyRequest; response: MetadataField }
  create_publication_theme: { method: 'POST'; request: CreatePublicationThemeRequest; response: PublicationThemeRecord }
  create_smart_folder: { method: 'POST'; request: CreateSmartFolderRequest; response: FolderCreated }
  create_snippet: { method: 'POST'; request: CreateSnippetRequest; response: SnippetRecord }
  create_tag: { method: 'POST'; request: CreateTagRequest; response: Tag }
  create_writing_goal: { method: 'POST'; request: CreateWritingGoalRequest; response: PublicItem }
  delete_publication_theme: { method: 'POST'; request: DeletePublicationThemeRequest; response: PublicationThemeDeleted }
  duplicate_publication_theme: { method: 'POST'; request: DuplicatePublicationThemeRequest; response: PublicationThemeRecord }
  history_client_activity: { method: 'POST'; request: HistoryClientActivityRequest; response: HistoryClientActivity }
  list_dashboards: { method: 'POST'; request: EmptyRequest; response: Array<DashboardRecord> }
  list_decisions: { method: 'POST'; request: DecisionsRequest; response: DecisionsResult }
  list_facets: { method: 'POST'; request: EmptyRequest; response: Array<FacetEntry> }
  list_publication_themes: { method: 'POST'; request: EmptyRequest; response: Array<PublicationThemeSummary> }
  list_smart_folders: { method: 'POST'; request: EmptyRequest; response: Array<SmartFolderRecord> }
  list_tags: { method: 'POST'; request: EmptyRequest; response: Array<TagEntry> }
  merge_item_draft: { method: 'POST'; request: MergeDraftRequest; response: MergeDraftResult }
  merge_tags: { method: 'POST'; request: MergeTagsRequest; response: MergedTags }
  mutate_note_task: { method: 'POST'; request: MutateNoteTaskRequest; response: PublicItem }
  name_device: { method: 'POST'; request: NameDeviceRequest; response: DeviceLabels }
  preview_decision: { method: 'POST'; request: DecisionRequest; response: DecisionPreview }
  preview_history_restore: { method: 'POST'; request: HistoryPreviewRequest; response: HistoryPreview }
  preview_publication_theme: { method: 'POST'; request: PreviewPublicationThemeRequest; response: JobId }
  query_items: { method: 'POST'; request: QueryItemsRequest; response: QueryItemsResult }
  query_label_passages: { method: 'POST'; request: QueryPassagesRequest; response: ResultPage<PassageRecord> }
  query_note_tasks: { method: 'POST'; request: QueryTasksRequest; response: ResultPage<TaskRecord> }
  query_snippets: { method: 'POST'; request: QuerySnippetsRequest; response: SnippetResults }
  read_calendar_buckets: { method: 'POST'; request: CalendarRequest; response: CalendarResults }
  read_changes: { method: 'POST'; request: ReadChangesRequest; response: ReadChangesResult }
  read_dashboard: { method: 'POST'; request: ReadDashboardRequest; response: DashboardRecord | null }
  read_dashboard_analytics: { method: 'POST'; request: AnalyticsRequest; response: DashboardAnalytics }
  read_dashboard_day_details: { method: 'POST'; request: DayDetailsRequest; response: DashboardDayDetails }
  read_device_labels: { method: 'POST'; request: DeviceLabelsRequest; response: DeviceLabels }
  read_export: { method: 'POST'; request: ReadRequest; response: Status }
  read_facet_counts: { method: 'POST'; request: FacetCountsRequest; response: Array<FacetCount> }
  read_history: { method: 'POST'; request: HistoryRequest; response: HistoryPage }
  read_history_item: { method: 'POST'; request: HistoryItemRequest; response: PublicItem }
  read_history_status: { method: 'POST'; request: EmptyRequest; response: HistoryStatus }
  read_item: { method: 'POST'; request: ReadItemRequest; response: PublicItem }
  read_items: { method: 'POST'; request: ReadItemsRequest; response: Array<PublicItem> }
  read_map: { method: 'POST'; request: ReadMapRequest; response: MapResult }
  read_metadata_fields: { method: 'POST'; request: EmptyRequest; response: Array<MetadataField> }
  read_note_connections: { method: 'POST'; request: ReadNoteConnectionsRequest; response: NoteConnections }
  read_page_export_issues: { method: 'POST'; request: PageIssuesRequest; response: Array<FactIssue> }
  read_project_context: { method: 'POST'; request: EmptyRequest; response: ProjectContext }
  read_publication_theme: { method: 'POST'; request: ReadThemeRequest; response: ThemeSnapshot }
  read_publication_theme_package: { method: 'POST'; request: ReadPublicationThemePackageRequest; response: PublicationThemeRecord }
  read_query_capabilities: { method: 'POST'; request: EmptyRequest; response: QueryCapabilities }
  read_snippet: { method: 'POST'; request: ReadSnippetRequest; response: SnippetRecord | null }
  read_snippet_usages: { method: 'POST'; request: ReadSnippetRequest; response: Array<SnippetUsage> }
  read_storage_status: { method: 'GET'; request: undefined; response: StorageStatus }
  read_sync_status: { method: 'POST'; request: EmptyRequest; response: SyncStatus }
  read_tag_tidying: { method: 'POST'; request: EmptyRequest; response: TagTidying }
  relabel_paragraphs: { method: 'POST'; request: RelabelRequest; response: Relabelled }
  remove_property: { method: 'POST'; request: RemovePropertyRequest; response: Removed }
  remove_tag: { method: 'POST'; request: RemoveTagRequest; response: Removed }
  rename_tag: { method: 'POST'; request: RenameTagRequest; response: Tag }
  resolve_decision: { method: 'POST'; request: ResolveDecisionRequest; response: ResolveDecisionResult }
  resolve_notes: { method: 'POST'; request: ResolveNotesRequest; response: Array<PublicItem> }
  restore_history: { method: 'POST'; request: HistoryRestoreRequest; response: HistoryStatus }
  restore_snippet: { method: 'POST'; request: ArchiveSnippetRequest; response: SnippetRecord }
  set_item_tags: { method: 'POST'; request: SetItemTagsRequest; response: SetItemTagsResult }
  set_project_timezone: { method: 'POST'; request: SetProjectTimezoneRequest; response: ProjectContext }
  set_start_page: { method: 'POST'; request: SetStartPageRequest; response: ProjectContext }
  start_export: { method: 'POST'; request: JobRequest; response: JobId }
  start_export_preview: { method: 'POST'; request: JobRequest; response: PreviewUrl }
  suggest_tags: { method: 'POST'; request: SuggestTagsRequest; response: Array<SuggestedTag> }
  sync_project: { method: 'POST'; request: EmptyRequest; response: SyncStatus }
  update_dashboard: { method: 'POST'; request: UpdateDashboardRequest; response: DashboardRecord }
  update_item: { method: 'POST'; request: UpdateItemRequest; response: PublicItem }
  update_item_meta: { method: 'POST'; request: UpdateItemMetaRequest; response: PublicItem }
  update_property_options: { method: 'POST'; request: UpdatePropertyOptionsRequest; response: MetadataField }
  update_publication_theme: { method: 'POST'; request: UpdatePublicationThemeRequest; response: PublicationThemeRecord }
  update_smart_folder: { method: 'POST'; request: UpdateSmartFolderRequest; response: SmartFolderRecord }
  update_snippet: { method: 'POST'; request: UpdateSnippetRequest; response: SnippetRecord }
  validate_publication_theme: { method: 'POST'; request: UpdatePublicationThemeRequest; response: PublicationThemeValidation }
  validate_query: { method: 'POST'; request: DocumentQueryRequest; response: QueryValidation }
}
