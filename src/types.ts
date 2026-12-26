export type FileCategory =
  "all" | "document" | "image" | "folder" | "code" | "audio" | "archive";
export type SearchMode = "normal" | "wildcard" | "regex" | "fuzzy" | "initials";
export type Placement = "left" | "right" | "top" | "bottom";
export type Arrangement = "column" | "row" | "grid";

export interface FileEntry {
  id: string;
  rootId: string;
  name: string;
  path: string;
  parent: string;
  kind: "file" | "directory";
  extension: string;
  size?: number;
  modified?: number;
  hidden?: boolean;
  created?:number;
  accessed?:number;
  readonly?:boolean;
}

export interface ConnectedRoot {
  id: string;
  name: string;
  absolutePath?: string;
  watchError?: string;
  count: number;
  lastIndexed: number;
  skipped: number;
  demo?: boolean;
  excludedPaths?:string[];
  /** local·network·webdav·cloud·removable */
  volume?: string;
  /** 네트워크 드라이브를 다시 확인하는 간격(분) */
  refreshMinutes?: number;
  /** 색인하지 않고 탐색만 하는 위치(홈·드라이브·볼륨) */
  browse?: boolean;
}

export interface Location {
  rootId: string;
  path: string;
}

export interface ExplorerTab {
  id: string;
  history: Location[];
  cursor: number;
  color?: string;
  locked?: boolean;
  title?: string;
}

export interface ExplorerPane {
  id: string;
  tabs: ExplorerTab[];
  activeTab: string;
  view: ExplorerView;
  columns?:SearchSortKey[];
  sort?:TableSort;
  group?:SearchSortKey|"none";
}
export type ExplorerView="list"|"grid"|"compact"|"content"|"icons-small"|"icons-medium"|"icons-large"|"icons-extra";

export interface SearchOptions {
  query: string;
  mode?: SearchMode;
  caseSensitive?: boolean;
  category: FileCategory;
  rootId: string;
  fullPath: boolean;
  showHidden?:boolean;
  showTemporary?:boolean;
  showRecycleBin?:boolean;
  limit?: number;
  offset?: number;
  sortBy?: SearchSortKey;
  descending?: boolean;
  // 결과가 없을 때 한/영 자판을 바꿔 다시 찾지 않는다.
  noCorrect?: boolean;
  // 이 폴더와 그 아래에서만 찾는다(rootId와 함께 쓴다).
  folder?: string;
  // 이 시각(ms)부터 수정한 항목만 찾는다.
  modifiedAfter?: number;
  // 이름과 함께 문서 본문에서도 찾는다.
  searchContent?: boolean;
}

export type SearchSortKey = "name" | "location" | "type" | "extension" | "size" | "modified" | "root" | "fullPath" | "created" | "accessed" | "attributes";
export interface TableSort { key: SearchSortKey; descending: boolean }

export interface SearchResult {
  entries: FileEntry[];
  total: number;
  elapsed: number;
  partial?: boolean;
  indexVersion?: number;
  scanned?: number;
  // 한/영 자판을 바꿔 찾았다면 실제로 찾은 검색어
  corrected?: string;
  // 본문 조건을 macOS Spotlight로 찾았으면 "spotlight"
  contentSource?: "spotlight";
  // 본문에서 찾은 파일의 id → 검색어가 든 문장
  snippets?: Record<string, string>;
}

export interface IndexProgress {
  rootId: string;
  count: number;
  directory: string;
}

export interface Favorite extends Location {
  name: string;
  kind?: "file" | "directory";
}

export interface QuickAccess {
  initialized: boolean;
  favorites: Favorite[];
  opened: (Favorite & { openedAt: number })[];
  recent: string[];
  // 여러 폴더에서 모아 둔 항목(모음)
  basket: Favorite[];
}

// 같은 문서로 보이는 파일들. 최근에 고친 것이 앞에 오고, newer는 고른 파일보다 최근에 고친 수다.
// dated는 가장 최근 파일이 고른 파일과 날짜·차수만 달라, 날마다 새로 쓴 다른 문서일 수도 있다는 뜻이다.
// similar는 날짜·차수나 이름 뒤에 붙은 말이 달라 같은 문서인지 사람이 확인해야 하는 파일이다.
export interface VersionList { title: string; entries: FileEntry[]; total: number; newer: number; dated: boolean; similar: FileEntry[] }
// 파일을 열 수 있는 앱(macOS)
export interface AppChoice { name: string; path: string; default: boolean }
// 고른 항목을 모으거나 보내는 작업. 탐색창과 검색 결과가 함께 쓴다.
export type FileTool = "collect" | "versions" | "openWith" | "sendZip" | "copyQuotedPath" | "copyFileUrl" | "copyNetworkPath";

// 본문 색인 상태(문서 수·크기·남은 문서)
export interface ContentStatus {
  enabled: boolean;
  documents: number;
  textBytes: number;
  diskBytes: number;
  sourceBytes: number;
  // 저장한 본문을 불러오는 중인지
  loading: boolean;
  pending: number;
  failed: number;
  skipped: number;
  limitBytes: number;
}

export interface QuickSuggestions {
  access: QuickAccess;
  warning?: string;
  entries: FileEntry[];
  // 색인에서 최근에 수정한 문서(최신순)
  recent?: FileEntry[];
  roots: ConnectedRoot[];
}

export interface FileClipboard {
  entries: Location[];
  cut: boolean;
}

export interface RenameRule {
  find: string;
  replace: string;
  regex: boolean;
  caseSensitive: boolean;
  preserveExtension: boolean;
  prefix: string;
  suffix: string;
  number: boolean;
  start: number;
  padding: number;
}

export interface TrashItem {
  id: string;
  rootId: string;
  path: string;
  name: string;
  deletedAt: number;
}

export interface FileProperties {
  path: string;
  files: number;
  directories: number;
  bytes: number;
  modified: number;
  sha256?: string;
  cached?: boolean;
  indexedAt?: number;
  /** 10초 안에 다 세지 못해 일부만 센 결과인지 */
  partial?: boolean;
  /** 지금 이 파일을 편집하고 있는 사람 */
  editor?: string | null;
}

export interface ImageResizeOptions {
  width: number;
  height: number;
  fit: "inside" | "cover" | "fill";
  format: "png" | "jpeg" | "webp";
  enlarge: boolean;
}

export interface OcrResult {
  text: string;
  confidence: number;
}

export interface ToolRequest {
  id: number;
  entry?: FileEntry;
  action:
    | "batchRename"
    | "preview"
    | "resizeImages"
    | "ocr"
    | "open"
    | "reveal"
    | "trashList"
    | "copy"
    | "cut"
    | "paste"
    | "mkdir"
    | "rename"
    | "trash"
    | "zip"
    | "unzip"
    | "properties"
    | "mkfile"
    | "nativeNew"
    | "duplicate"
    | "hash"
    | "terminal"
    | "openNewTab"
    | "searchHere"
    | "openOtherPane"
    | "copyOtherPane"
    | "moveOtherPane"
    | "copyPath"
    | "copyName"
    | "copyRelativePath"
    | "copyMarkdown"
    | "selectAll"
    | "invertSelection"
    | "toggleHidden"
    | "refresh"
    | "favorite"
    | "stats"
    | "duplicates"
    | "compare"
    | "exportList"
    | "uuencode"
    | "uudecode"
    | "mkdirs"
    | "nextVersion"
    | FileTool;
}

export type FileAction =
  | "undo"
  | "redo"
  | "mkdir"
  | "mkdirs"
  | "mkfile"
  | "duplicate"
  | "nextVersion"
  | "terminal"
  | "rename"
  | "batchRename"
  | "copy"
  | "move"
  | "trash"
  | "restore"
  | "zip"
  | "unzip"
  | "properties"
  | "hash"
  | "reveal"
  | "open"
  | "resizeImages"
  | "ocr";
export interface FileOperation {
  action: FileAction;
  entries?: Location[];
  destination?: Location;
  name?: string;
  // 목록으로 이름 바꾸기의 새 이름들, 또는 한꺼번에 만들 폴더들
  names?: string[];
  rule?: RenameRule;
  trashId?: string;
  image?: ImageResizeOptions;
  language?: "kor+eng" | "eng" | "kor";
  conflict?: ConflictRequest;
}

// 이름이 겹칠 때의 처리 방법: 먼저 묻기 · 바꾸기(폴더는 합치기) · 둘 다 보관 · 건너뛰기
export type ConflictChoice = "ask" | "replace" | "both" | "skip";
export interface ConflictRequest { all?: ConflictChoice; each?: Record<string, ConflictChoice> }
interface ConflictSide { directory: boolean; size: number; modified: number | null }
// 옮기려는 항목과 대상 폴더에 이미 있는 같은 이름의 항목
export interface ConflictItem { key: string; name: string; source: ConflictSide | null; target: ConflictSide | null }

// 파일 작업 결과. undo가 있으면 그 이름의 작업을 되돌릴 수 있다.
export interface OperationResult {
  count?: number;
  skipped?: number;
  // 여러 폴더 만들기에서 이미 있어 그대로 둔 폴더 수
  existing?: number;
  // 글이나 그림을 붙여넣어 새 파일을 만들었는지
  created?: boolean;
  names?: string[];
  // 복사·이동에서 이름이 겹쳐 번호를 붙인 항목 수
  numbered?: number;
  label?: string;
  // 되돌릴 수 있으면 작업 이름과, 알림의 단추가 그 작업만 되돌리게 하는 번호
  undo?: string;
  undoId?: number;
  // 휴지통이 없는 위치라 되살릴 수 없게 지워진 항목 수
  lost?: number;
  // 되돌리려 했지만 그 뒤에 옮겨지거나 지워져 빠진 항목 수
  missing?: number;
  // 막힌 실행 취소를 건너뛴 뒤 다음에 되돌릴 작업 이름
  next?: string | null;
  conflicts?: ConflictItem[];
}

// 엔진이 문서에서 읽은 조각: 제목(시트·슬라이드 이름), 글, 표
export type DocumentBlock = { type: "title"; text: string } | { type: "text"; text: string } | { type: "table"; rows: string[][] };
// 문서 미리보기 내용. 읽지 못한 이유(notice)와 지금 편집 중인 사람(editor)도 함께 온다.
export interface DocumentContent {
  blocks: DocumentBlock[];
  image?: string | null;
  notice?: string | null;
  truncated: boolean;
  editor?: string | null;
}

// 이름을 붙여 저장한 검색 조건. 다른 PC에서 가져온 것은 폴더 번호 대신 folder에 폴더 경로를 적는다.
export interface SavedSearch {
  id: string;
  name: string;
  query: string;
  mode: SearchMode;
  category: FileCategory;
  scope: string;
  fullPath: boolean;
  caseSensitive: boolean;
  columns?: string[];
  sort?: TableSort;
  within?: Location;
  folder?: string;
  period?: import("./searchConditions").SearchPeriod;
  searchContent?: boolean;
}
