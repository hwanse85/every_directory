import {usePreferences} from "./preferences";
import {AdvancedPreferences} from "./components/AdvancedPreferences";
import {ClipboardHistory} from "./components/ClipboardHistory";
import {
  useCallback,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type CSSProperties,
} from "react";
import {
  ArrowUpRight,
  CheckCheck,
  ChevronDown,
  ChevronRight,
  CircleHelp,
  Home,
  ClipboardList,
  Binary,
  FileOutput,
  Eye,
  Copy,
  PieChart,
  SquareTerminal,
  Trash2,
  Command,
  Database,
  Download,
  Folder,
  FolderClock,
  FolderOpen,
  FolderPlus,
  FolderSearch,
  FolderTree,
  Grid2X2,
  HardDrive,
  History,
  Keyboard,
  Layers,
  LayoutPanelLeft,
  LoaderCircle,
  Package,
  PackagePlus,
  PanelBottom,
  PanelLeft,
  PanelRight,
  PanelTop,
  Plus,
  RefreshCw,
  Search,
  Settings2,
  ShieldCheck,
  SlidersHorizontal,
  Star,
  X,
  Zap,
  Wrench,
  CopyPlus,
  Files,
  GitCompareArrows,
  Image,
  TextCursorInput,
  Archive,
  FilePlus2,
  Moon,
  Sun,
  PanelBottomClose,
  PanelLeftClose,
  PanelRightClose,
  PanelTopClose,
  ScanSearch,
  Monitor,
  Hash,
  Cloud,
  Globe,
  Network,
  Usb,
  FileText,
  Code2,
  Play,
  Undo2,
  Redo2,
} from "lucide-react";
import {
  IndexClient,
  desktopControl,
  quickAccess,
  isDesktop,
  isMac,
  supportsOCR,
  writeClipboard,
  connectLocation,
  type DesktopStatus,
  type CodecJob,
  checkUpdate,
  watchOperations,
  operationJustStarted,
  cancelledMessage,
  partlyDoneMessage,
  skippableMessage,
  openWith,
  zipToClipboard,
  windowsShell,
  windowsFileMenu,
} from "./client";
import { demoRoots, createDemoEntries } from "./demo";
import { readPreference, savePreference } from "./storage";
import type {
  Arrangement,
  ConnectedRoot,
  ExplorerPane,
  Favorite,
  FileCategory,
  FileEntry,
  FileClipboard,
  FileTool,
  AppChoice,
  IndexProgress,
  Location,
  Placement,
  SearchResult,
  QuickAccess,
  SavedSearch,
  SearchMode,
  ToolRequest,
  TableSort,
  ConflictChoice,
  ConflictItem,
  OperationResult,
} from "./types";
import { Explorer, createPane, createTab } from "./components/Explorer";
import { FileTable, type FileCursor } from "./components/FileTable";
import { SearchColumnPicker } from "./components/SearchColumnPicker";
import { normalizeSearchColumns, normalizeTableSort } from "./searchColumns";
import { restorePaneState } from "./tabs";
import { Modal } from "./components/Modal";
import { FolderPicker } from "./components/FolderPicker";
import { Preview } from "./components/Preview";
import { ResizeHandle } from "./components/ResizeHandle";
import { CommandPalette, type QuickCommand } from "./components/CommandPalette";
import { ConflictDialog } from "./components/ConflictDialog";
import { exportEntries } from "./export";
import {IndexExclusions} from "./components/IndexExclusions";
import { FileContextMenu } from "./components/FileContextMenu";
import { FileActions, fileTools } from "./components/FileActions";
import { Basket } from "./components/Basket";
import { Versions } from "./components/Versions";
import { OpenWith } from "./components/OpenWith";
import { HelpCenter } from "./components/HelpCenter";
import { JobBar } from "./components/JobBar";
import { QuickToolbar, normalizeToolbar, type ToolbarAction } from "./components/QuickToolbar";
import { locationLabel, locationPath, fileUri, displayPath } from "./paths";
import { shortcutLabel } from "./quickSearch";
import { fileDragErrorEvent } from "./fileDrag";
import { useSearchInput } from "./useSearchInput";
import { SearchTextInput } from "./components/SearchTextInput";
import { AboutPanel } from "./components/AboutPanel";
import { ContentSearchNotice } from "./components/ContentSearchNotice";
import { normalizePeriod, periodStart, searchableLocation, searchPeriods, type SearchPeriod } from "./searchConditions";
import { SettingsTransfer } from "./components/SettingsTransfer";
import { applyStored, collectSettings, defaultToolbarItems, findLocation, folderNote, mergeSearches, readSettings, type FolderState, type Settings, type SettingsFile } from "./settingsFile";

const filters = [
  { id: "all", icon: Search, name: "전체" },
  { id: "document", icon: FileText, name: "문서" },
  { id: "image", icon: Image, name: "이미지" },
  { id: "folder", icon: Folder, name: "폴더" },
  { id: "code", icon: Code2, name: "코드" },
  { id: "audio", icon: Play, name: "미디어" },
  { id: "archive", icon: Archive, name: "압축" },
] as const;
const toolCards = [
  {
    action: "basket",
    title: "모음",
    detail: "여러 폴더에서 담은 파일을 한 번에 보내기",
    icon: Package,
  },
  {
    action: "versions",
    title: "버전 모아 보기",
    detail: "같은 문서의 v1·v2·최종본을 최신순으로 확인",
    icon: Layers,
  },
  {
    action: "mkdirs",
    title: "여러 폴더 만들기",
    detail: "엑셀·메모에 적은 폴더 구조를 한 번에 생성",
    icon: FolderTree,
  },
  {
    action: "batchRename",
    title: "일괄 이름 변경",
    detail: "규칙이나 엑셀 목록으로 바꾸고 미리 확인",
    icon: TextCursorInput,
  },
  {
    action: "duplicates",
    title: "중복 파일 찾기",
    detail: "이름이 다른 동일 파일도 SHA-256으로 확인",
    icon: Files,
  },
  {
    action: "compare",
    title: "두 폴더 비교",
    detail: "두 탐색창의 파일 경로와 내용 차이 확인",
    icon: GitCompareArrows,
  },
  {
    action: "stats",
    title: "폴더 용량 분석",
    detail: "종류별 사용량과 용량이 큰 파일 확인",
    icon: HardDrive,
  },
  {
    action: "resizeImages",
    title: "이미지 크기·형식 변환",
    detail: "PNG·JPEG·WebP 사본을 일괄 생성",
    icon: Image,
  },
  {
    action: "hash",
    title: "파일 무결성 확인",
    detail: "선택한 파일의 SHA-256 해시 계산",
    icon: Hash,
  },
  {
    action: "duplicate",
    title: "선택 파일 복제",
    detail: "원본 옆에 이름 충돌 없는 사본 생성",
    icon: CopyPlus,
  },
  {
    action: "copyOtherPane",
    title: "다른 창으로 전송",
    detail: "대상 폴더를 확인하고 선택 파일 복사",
    icon: ArrowUpRight,
  },
  {
    action: "zip",
    title: "ZIP 압축",
    detail: "선택한 여러 파일과 폴더를 한 번에 압축",
    icon: Archive,
  },
  {
    action: "unzip",
    title: "ZIP 압축 풀기",
    detail: "새 폴더에 안전하게 압축 해제",
    icon: FolderOpen,
  },
  {
    action: "mkfile",
    title: "새 텍스트 파일",
    detail: "현재 폴더에 빈 텍스트 파일 생성",
    icon: FilePlus2,
  },
  {
    action: "trashList",
    title: "앱 휴지통·복원",
    detail: "앱에서 삭제한 파일을 원래 위치로 복원",
    icon: Archive,
  },
] as const;
// 데스크톱 앱의 파일 엔진이 있어야 쓸 수 있는 도구
const desktopTools = ["stats", "duplicates", "compare", "basket", "versions", "mkdirs"];
const demoEntries = createDemoEntries();
// 상단 편의 아이콘으로 고를 수 있는 전체 항목.
const knownToolbarItems = ["newTab", "newFolder", "refresh", "undo", "redo", "clipboard", "uuencode", "uudecode", "home", "hidden", "copyOtherPane", "compare", "stats", "duplicates", "batchRename", "terminal", "trashList", "quickSearch", "palette", "basket", "versions", "mkdirs"];
// 색인 없이 탐색만 하는 위치(홈·드라이브·볼륨)의 id인지 확인한다.
const isPlace = (id: string) => id.startsWith("pc:");
// 휴지통이 없는 위치(네트워크 드라이브·USB 메모리)에서 지워진 항목은 되돌릴 수 없다고 알린다.
const lostNotice = (count: number) => `끝났습니다. 휴지통이 없는 위치라 ${count.toLocaleString()}개는 완전히 지워져 되돌릴 수 없습니다.`;
// 검색 방식 옆 도움말 툴팁에 보여 줄 짧은 사용법. 자세한 설명은 도움말의 section 절에 있다.
const searchModeHelp: Record<SearchMode, { title: string; summary: string; examples: [string, string][]; section: string }> = {
  initials: { title: "초성 + 일반", summary: "한글 초성이나 이름 일부로 찾습니다. 공백은 AND입니다.", examples: [["ㅂㄱㅅ", "보고서"], ["ㅇㅁ 보고", "업무 보고.pdf"], ["보고ㅅ", "초성과 글자 섞기"], ["ㅂㄱㅅ2026", "보고서-2026 (기호 건너뜀)"]], section: "help-mode-initials" },
  normal: { title: "일반", summary: "글자가 이름에 들어 있으면 찾습니다. 연산자를 함께 씁니다.", examples: [["업무 보고서", "두 단어 모두"], ["보고서|계획서", "둘 중 하나(OR)"], ["업무 !초안", "초안 제외"], ["ext:pdf size:>10mb", "확장자·크기"], ["kind:문서 dc:today", "종류·만든 날짜"], ['content:"계약 해지"', "본문(설정에서 켬)"]], section: "help-search-operators" },
  wildcard: { title: "와일드카드", summary: "이름 전체를 모양으로 비교합니다. *는 여러 글자, ?는 정확히 한 글자.", examples: [["*보고서*.pdf", "보고서가 든 PDF"], ["IMG_????.jpg", "IMG_0042.jpg"], ["보고서", "이름이 정확히 '보고서'일 때만"]], section: "help-mode-wildcard" },
  regex: { title: "정규식", summary: "입력 전체를 정규식으로 해석합니다. 전후방 탐색·역참조는 지원하지 않습니다.", examples: [["^IMG_\\d{4}\\.jpg$", "IMG_ 뒤 숫자 4자리"], ["(보고서|계획서)\\.", "‘보고서.’나 ‘계획서.’가 든 이름"], ["\\d{4}-\\d{2}", "2026-03 같은 날짜"]], section: "help-mode-regex" },
  fuzzy: { title: "퍼지 · 오타 허용", summary: "3~5글자는 오타 1자, 6글자 이상은 2자까지 허용합니다. 정확한 결과가 먼저 나옵니다.", examples: [["redme", "README.md"], ["configuratoin", "configuration.json"], ["회의룩", "회의록_2026-03.docx"]], section: "help-mode-fuzzy" },
};
const sampleRoots = demoRoots.map((r) => ({
  ...r,
  count: demoEntries.filter((e) => e.rootId === r.id).length,
}));
const defaultPanes = [
  createPane({ rootId: "demo-projects", path: "Every Directory" }),
  createPane({ rootId: "demo-documents", path: "" }),
];
const initialFavorites: Favorite[] = [
  { rootId: "demo-projects", path: "Every Directory", name: "Every Directory" },
  { rootId: "demo-documents", path: "업무 문서", name: "업무 문서" },
  { rootId: "demo-projects", path: "Brand Assets", name: "Brand Assets" },
];

interface SavedWorkspace {
  id: string;
  name: string;
  panes: ExplorerPane[];
  placement: Placement;
  ratio: number;
  paneRatio: number;
  arrangement: Arrangement;
  searchVisible?: boolean;
}

// 저장된 탐색창 구조가 현재 버전에서 읽을 수 있는지 확인한다.
// 연결 폴더가 놓인 드라이브 종류를 사용자에게 보이는 이름으로 바꾼다.
function volumeLabel(volume?: string): string {
  return volume === "network" ? "네트워크" : volume === "webdav" ? "WebDAV" : volume === "cloud" ? "클라우드" : volume === "removable" ? "이동식" : "로컬";
}

function restorePanes(): ExplorerPane[] {
  return restorePaneState(readPreference<unknown>("panes",null),defaultPanes);
}

// 검색, 폴더 연결과 여러 탐색창을 하나의 작업 공간으로 연결한다.
export default function App() {
  const client = useMemo(() => new IndexClient(), []);
  const [roots, setRoots] = useState<ConnectedRoot[]>(
    isDesktop ? [] : sampleRoots,
  );
  const [panes, setPanes] = useState<ExplorerPane[]>(restorePanes);
  const [activePane, setActivePane] = useState(panes[0].id);
  const [ready, setReady] = useState(false);
  // 저장된 색인을 다 읽으면 true. 그 전에도 탐색창과 파일 작업은 쓸 수 있고 검색만 기다린다.
  const [indexReady, setIndexReady] = useState(!isDesktop);
  const [revision, setRevision] = useState(0);
  const [query, setQuery] = useState("");
  const [mode, setMode] = useState<SearchMode>(
    readPreference<SearchMode>("defaultSearchMode", "initials"),
  );
  const [defaultMode, setDefaultMode] = useState<SearchMode>(
    readPreference("defaultSearchMode", "initials"),
  );
  const searchEditing = useSearchInput(mode, setQuery);
  const composingSearch = searchEditing.composing;
  const [onboarding, setOnboarding] = useState(false);
  // 첫 실행 때 권하는 폴더와 고른 폴더, 여러 폴더를 차례로 색인할 때의 진행(몇 번째/전체)
  const [suggested, setSuggested] = useState<(FolderState & { company?: boolean })[]>();
  const [suggestedPicked, setSuggestedPicked] = useState<string[]>([]);
  // 부서 기본 설정의 즐겨찾기. 첫 폴더 연결이 끝나야 위치를 찾을 수 있어 그때까지 들고 있는다.
  const [firstFavorites, setFirstFavorites] = useState<string[]>([]);
  const [bulkIndex, setBulkIndex] = useState<{ current: number; total: number; started: number }>();
  const [caseSensitive, setCaseSensitive] = useState(
    readPreference("caseSensitive", false),
  );
  const [searchError, setSearchError] = useState("");
  const [folderPicker, setFolderPicker] = useState(false);
  const [exclusionRoot,setExclusionRoot]=useState<ConnectedRoot>();
  const [networkTarget,setNetworkTarget]=useState("");
  const [networkBusy,setNetworkBusy]=useState(false);
  const serverVersion = useRef("");
  const [category, setCategory] = useState<FileCategory>("all");
  const [scope, setScope] = useState("");
  // 고른 폴더와 그 아래에서만 찾기. 고른 순간의 폴더를 기억하므로 탐색창을 옮겨도 바뀌지 않는다.
  const [within, setWithin] = useState<Location>();
  // 색인하지 않아 바로 찾을 수 없는 폴더. 연결해서 찾을지 묻는다.
  const [unindexed, setUnindexed] = useState<Location>();
  const [period, setPeriod] = useState<SearchPeriod>("");
  const {preferences}=usePreferences();
  // 이름과 함께 문서 본문에서도 찾기. 본문 색인을 켠 뒤에만 실제로 쓴다.
  const [searchContent, setSearchContent] = useState(readPreference<unknown>("searchContent", false) === true);
  const withContent = isDesktop && searchContent && preferences.contentSearch;
  // 본문을 아직 다 읽지 않았는지
  const [readingContent, setReadingContent] = useState(false);
  useEffect(() => { savePreference("searchContent", withContent); }, [withContent]);
  const [toolsTab,setToolsTab]=useState<"files"|"clipboard">("files");
  // 상단 편의 아이콘의 표시 항목과 순서. 알 수 없는 항목은 불러올 때 버린다.
  const [toolbarItems,setToolbarItems]=useState<string[]>(()=>normalizeToolbar(readPreference<unknown>("toolbarItems",null),knownToolbarItems,defaultToolbarItems));
  const [fullPath, setFullPath] = useState(readPreference("fullPath", false));
  const [searchColumns, setSearchColumns] = useState(() =>
    normalizeSearchColumns(readPreference("searchColumns", null)),
  );
  const [searchSort,setSearchSort]=useState<TableSort|undefined>(()=>normalizeTableSort(readPreference("searchSort",null)));
  const [fileColors,setFileColors]=useState(()=>readPreference<unknown>("fileColors",false)===true);
  useEffect(()=>{savePreference("fileColors",fileColors);},[fileColors]);
  const [searchPage,setSearchPage]=useState({key:"",offset:0});
  // 한/영 자판 보정 없이 그대로 찾기로 한 검색어
  const [literalQuery,setLiteralQuery]=useState("");
  const noCorrect=!!query&&literalQuery===query;
  // 검색 결과에 영향을 주는 설정만 검색 조건으로 본다. 글자 크기·따라가기 같은 설정을 바꿔도 결과와 선택을 유지한다.
  const searchPreferences=[preferences.showHidden,preferences.showTemporary,preferences.showRecycleBin,preferences.searchPageSize];
  const searchPreferencesKey=JSON.stringify(searchPreferences);
  const searchConditionKey=JSON.stringify([query,mode,caseSensitive,category,scope,within,period,withContent,fullPath,searchSort,searchPreferences,noCorrect]);
  const searchKey=JSON.stringify([searchConditionKey,revision]);
  const lastSearchCondition=useRef("");
  const searchOffset=searchPage.key===searchKey?searchPage.offset:0;
  useEffect(()=>{setSearchPage(previous=>previous.key===searchKey?previous:{key:searchKey,offset:0});},[searchKey]);
  const [result, setResult] = useState<SearchResult>({
    entries: [],
    total: 0,
    elapsed: 0,
  });
  const [searchSelection,setSearchSelection]=useState<FileEntry[]>([]);
  const [searchCursor,setSearchCursor]=useState<FileCursor>();
  // 탐색 전용 위치. 탐색창·트리·주소 입력에는 연결 폴더와 함께 쓰고, 검색에는 쓰지 않는다.
  const [places,setPlaces]=useState<ConnectedRoot[]>([]);
  const allRoots=useMemo(()=>[...roots,...places],[roots,places]);
  useEffect(()=>{
    if(!isDesktop)return;
    // 드라이브를 꽂거나 빼면 창으로 돌아올 때 목록을 다시 읽는다.
    const load=()=>void client.request<ConnectedRoot[]>("places").then(setPlaces).catch(()=>undefined);
    load();window.addEventListener("focus",load);
    return()=>window.removeEventListener("focus",load);
  },[client]);
  // 검색 결과 목록 안에서 이름을 고치는 항목과, 바꾼 뒤 다시 검색했을 때 고를 새 경로.
  const [searchRenaming,setSearchRenaming]=useState<{id:string;token:number}>();
  const renamedResult=useRef<{rootId:string;path:string;at:number}|undefined>(undefined);
  const [searchTool,setSearchTool]=useState<ToolRequest>();
  const [searchTransfer,setSearchTransfer]=useState<{action:"copy"|"move";paneId:string}>();
  const [searchTransferBusy,setSearchTransferBusy]=useState(false);
  const [searching, setSearching] = useState(false);
  const [latency, setLatency] = useState(0);
  const [selected, setSelected] = useState<FileEntry>();
  const [revealTargets, setRevealTargets] = useState<
    Record<string, FileEntry | undefined>
  >({});
  const [scanning, setScanning] = useState(false);
  const [progress, setProgress] = useState<IndexProgress>();
  const [placement, setPlacement] = useState<Placement>(() => {
    const saved = readPreference<Placement>("placement", "left");
    return ["left", "right", "top", "bottom"].includes(saved) ? saved : "left";
  });
  const [ratio, setRatio] = useState(() =>
    Math.max(25, Math.min(70, Number(readPreference("ratio", 43)) || 43)),
  );
  const [paneRatio, setPaneRatio] = useState(() =>
    Math.max(20, Math.min(80, Number(readPreference("paneRatio", 50)) || 50)),
  );
  const [arrangement, setArrangement] = useState<Arrangement>(() => {
    const saved = readPreference<Arrangement>("arrangement", "column");
    return ["column", "row", "grid"].includes(saved) ? saved : "column";
  });
  const [layoutOpen, setLayoutOpen] = useState(false);
  // 검색 영역은 필요할 때만 펼친다. 숨겨도 검색어·결과·선택은 그대로 유지한다.
  const [searchVisible, setSearchVisible] = useState(() => readPreference<unknown>("searchVisible", true) !== false);
  const searchVisibleRef = useRef(searchVisible);
  searchVisibleRef.current = searchVisible;
  const focusSearchPending = useRef(false);
  // 검색 영역을 펼친 직후, 화면에 나타난 입력칸에 초점을 둔다.
  useLayoutEffect(() => {
    if (!searchVisible || !focusSearchPending.current) return;
    focusSearchPending.current = false;
    searchInput.current?.focus();
    searchInput.current?.select();
  }, [searchVisible]);
  const [sidebarCollapsed, setSidebarCollapsed] = useState(readPreference("sidebarCollapsed", false));
  useEffect(() => { savePreference("sidebarCollapsed", sidebarCollapsed); }, [sidebarCollapsed]);
  const [modal, setModal] = useState<
    | "folders"
    | "settings"
    | "help"
    | "commands"
    | "tools"
    | "saveSearch"
    | "saveWorkspace"
    | "basket"
    | null
  >(null);
  // 도움말을 열 때 바로 보여 줄 절(예: 검색 방식).
  const [helpSection, setHelpSection] = useState<string>();
  // 설정 창 닫기 요청. 사용자 설정 편집기가 저장하지 않은 변경을 확인한 뒤 닫는다.
  const settingsClose = useRef<() => void>(() => setModal(null));
  const [toolRequest, setToolRequest] = useState<
    ToolRequest & { paneId: string }
  >();
  const [clipboard, setClipboard] = useState<FileClipboard>();
  const [preview, setPreview] = useState<FileEntry>();
  // undo·redo(작업 이름)가 있으면 알림에 ‘실행 취소’·‘다시 실행’ 단추를, action이 있으면 이어서 할 일의 단추를 붙인다. undoId는 그 작업의 번호다.
  const [toast, setToast] = useState<{ message: string; error?: boolean; keep?: boolean; undo?: string; redo?: string; undoId?: number; action?: { label: string; run: () => void } }>();
  // 여러 폴더에서 담아 둔 항목. 빠른 검색 창과 함께 쓴다.
  const [basket, setBasket] = useState<Favorite[]>([]);
  const [versionsOf, setVersionsOf] = useState<FileEntry>();
  const [appChoice, setAppChoice] = useState<{ entry: FileEntry; apps: AppChoice[] }>();
  const [history, setHistory] = useState<{ undo?: string; redo?: string }>({});
  const [conflicts, setConflicts] = useState<{ items: ConflictItem[]; moving: boolean; answer: (choices?: Record<string, ConflictChoice>) => void }>();
  const [favorites, setFavorites] = useState<Favorite[]>(
    readPreference("favorites", initialFavorites),
  );
  const [recent, setRecent] = useState<string[]>(readPreference("recent", []));
  const [savedSearches, setSavedSearches] = useState<SavedSearch[]>(
    readPreference("savedSearches", []),
  );
  const [savedWorkspaces, setSavedWorkspaces] = useState<SavedWorkspace[]>(
    readPreference("savedWorkspaces", []),
  );
  const [presetName, setPresetName] = useState("");
  const [theme, setTheme] = useState<"light" | "dark" | "system">(
    readPreference("theme", "light"),
  );
  const [systemDark, setSystemDark] = useState(
    window.matchMedia("(prefers-color-scheme: dark)").matches,
  );
  const [density, setDensity] = useState<"comfortable" | "compact">(
    readPreference("density", "comfortable"),
  );
  const [desktop, setDesktop] = useState<DesktopStatus>();
  const [shortcutDraft, setShortcutDraft] = useState("");
  const [shortcutSaving, setShortcutSaving] = useState(false);
  const [searchContext, setSearchContext] = useState<{
    entry: FileEntry;
    x: number;
    y: number;
  }>();
  const closeSearchContext = useCallback(() => setSearchContext(undefined), []);
  const searchInput = useRef<HTMLInputElement>(null);
  const toastBox = useRef<HTMLDivElement>(null);
  const panesRef = useRef(panes);
  panesRef.current = panes;
  const measurementStart = useRef(0);
  const layoutRef = useRef<HTMLDivElement>(null);
  const scanLock = useRef(false);
  const demo = roots.length > 0 && roots.every((r) => r.demo);
  const count = roots.reduce((total, root) => total + root.count, 0);
  // 활성 탐색창이 지금 보는 폴더
  const activeLocation = (() => {
    const pane = panes.find((p) => p.id === activePane) ?? panes[0];
    const tab = pane.tabs.find((t) => t.id === pane.activeTab) ?? pane.tabs[0];
    return tab.history[tab.cursor];
  })();
  const withinName = within && (within.path.split("/").pop() || roots.find((root) => root.id === within.rootId)?.name || "고른 폴더");
  // 검색어 말고 결과를 좁히는 조건(유형·폴더·기간)이 있는지
  const conditioned = category !== "all" || !!scope || !!within || !!period;
  const effectiveTheme =
    theme === "system" ? (systemDark ? "dark" : "light") : theme;
  useLayoutEffect(() => {
    document.documentElement.dataset.theme = effectiveTheme;
    document.documentElement.dataset.density = density;
    savePreference("theme", theme);
    savePreference("density", density);
  }, [effectiveTheme, theme, density]);
  useEffect(() => {
    const media = window.matchMedia("(prefers-color-scheme: dark)");
    function changed() {
      setSystemDark(media.matches);
    }
    media.addEventListener("change", changed);
    return () => media.removeEventListener("change", changed);
  }, []);
  useEffect(() => {
    if (!isDesktop) return;
    let disposed = false;
    const removers: (() => void)[] = [];
    // 트레이에서 선택한 작업을 현재 작업 공간에 연결한다.
    async function connectDesktop() {
      const { listen } = await import("@tauri-apps/api/event");
      const unlisten = await listen<string>("ed-desktop", (event) => {
        if (disposed) return;
        if (event.payload === "search") requestAnimationFrame(focusSearch);
        else if (event.payload === "tools") setModal("tools");
        else if (event.payload === "folders") setModal("folders");
        else if (event.payload === "settings") setModal("settings");
        else if (event.payload === "settings-changed")
          void desktopControl().then(setDesktop);
      });
      if (disposed) unlisten();
      else removers.push(unlisten);
      const unlistenError = await listen<string>("ed-desktop-error", (event) =>
        setToast({ message: event.payload, error: true }),
      );
      if (disposed) unlistenError();
      else removers.push(unlistenError);
      const unlistenQuick = await listen<QuickAccess>(
        "ed-quick-changed",
        (event) => {
          if (!disposed) {
            setFavorites(event.payload.favorites);
            setRecent(event.payload.recent);
            setBasket(event.payload.basket);
          }
        },
      );
      if (disposed) unlistenQuick();
      else removers.push(unlistenQuick);
      const status = await desktopControl();
      if (!disposed) {
        setDesktop(status);
        setDefaultMode(status.defaultSearchMode);
        setMode(status.defaultSearchMode);
      }
    }
    void connectDesktop().catch((cause) =>
      setToast({ message: String(cause), error: true }),
    );
    return () => {
      disposed = true;
      removers.forEach((remove) => remove());
    };
  }, []);
  const vertical = placement === "top" || placement === "bottom";
  const reverse = placement === "right" || placement === "bottom";

  // 검색 영역을 펼치고 검색어 입력칸에 초점을 둔다(이미 보이면 초점만 옮긴다).
  function focusSearch() {
    if (searchVisibleRef.current) {
      searchInput.current?.focus();
      searchInput.current?.select();
      return;
    }
    focusSearchPending.current = true;
    setSearchVisible(true);
  }
  // 활성 탐색창과, 그 목록에서 고른 항목(없으면 첫 항목)으로 초점을 옮기는 함수
  const activeExplorer = () => document.querySelector(".explorer-pane.active") ?? document.querySelector(".explorer-pane");
  function focusList() {
    const pane = activeExplorer();
    (pane?.querySelector<HTMLElement>(".file-row.selected") ?? pane?.querySelector<HTMLElement>('.file-row[tabindex="0"]') ?? pane?.querySelector<HTMLElement>(".file-scroll"))?.focus();
  }
  // F10으로 지금 영역의 단추에 간다. 다시 누르면 위쪽 도구 → 사이드바 → 활성 탐색창의 목록으로 넘어간다.
  // Tab은 검색창과 목록 사이를 바로 오가는 데 쓰므로, 그 밖의 단추에는 이 키로 들어간 뒤 Tab으로 옮겨 다닌다.
  function focusTools() {
    const here = document.activeElement;
    const region = here?.closest(".search-panel, .explorer-pane, .app-header, .sidebar") ?? activeExplorer();
    const inContent = here === searchInput.current || !!here?.closest(".file-scroll") || !region?.contains(here);
    const tools = inContent ? region?.querySelector(".search-refinements, .file-action-bar") : undefined;
    const sidebar = region?.matches(".app-header") ? document.querySelector(".sidebar:not([inert])") : undefined;
    const next = tools ?? sidebar ?? (region?.matches(".search-panel, .explorer-pane") ? document.querySelector(".app-header") : undefined);
    if (next) next.querySelector<HTMLElement>("button:enabled, select:enabled, input:enabled")?.focus();
    else focusList();
  }
  // 검색 영역을 접는다. 초점이 검색 안에 있었으면 먼저 활성 탐색창 목록으로 옮긴다.
  function hideSearch() {
    if (document.activeElement?.closest(".search-panel")) focusList();
    setSearchVisible(false);
  }
  // 검색 영역 보이기·숨기기를 전환한다.
  function toggleSearch() {
    if (searchVisibleRef.current) hideSearch();
    else focusSearch();
  }

  // 오류와 처리 결과를 잠시 표시한다.
  // 방금 끝난 파일 작업. 곧이어 나오는 완료 알림에 ‘실행 취소’ 단추를 이어 붙인다.
  const finished = useRef<{ label?: string; undoId?: number; lost?: number; at: number } | undefined>(undefined);
  const notify = useCallback((message: string, error = false) => {
    const recent = finished.current && performance.now() - finished.current.at < 3000 ? finished.current : undefined;
    finished.current = undefined;
    // 이름 충돌 창에서 취소한 것은 오류가 아니다.
    const problem = error && !message.includes(cancelledMessage);
    // 도중에 멈췄어도 먼저 끝난 항목이 있으면 오류와 함께 되돌리기 단추를 보여 준다.
    const partly = problem && message.includes(partlyDoneMessage) ? "먼저 끝난 항목" : undefined;
    setToast({ message: !problem && recent?.lost ? lostNotice(recent.lost) : message.replace(/^Error: /, ""), error: problem, undo: problem ? partly : recent?.label, undoId: problem ? undefined : recent?.undoId });
  }, []);
  useEffect(() => watchOperations(
    (items, moving) => new Promise((resolve) => setConflicts({ items, moving, answer: (choices) => { setConflicts(undefined); resolve(choices); } })),
    (result) => {
      finished.current = { label: result.undo, undoId: result.undoId, lost: result.lost, at: performance.now() };
      if (result.undo) setHistory({ undo: result.undo });
      setToast({ message: result.lost ? lostNotice(result.lost) : `${result.undo} 완료`, undo: result.undo, undoId: result.undoId });
    },
  ), []);
  // 마지막 파일 작업을 되돌리거나(back) 되돌린 작업을 다시 실행한다. 알림의 단추는 그 알림의 작업 번호(undoId)를 넘겨, 그사이 다른 창에서 한 작업은 되돌리지 않는다.
  const reverting = useRef(false);
  const revertLast = useCallback(async (back: boolean, undoId?: number) => {
    if (reverting.current) return;
    reverting.current = true;
    try {
      const result = await client.request<OperationResult>("operation", { action: back ? "undo" : "redo", undoId });
      const missing = result.missing ? ` (${result.missing}개는 그 뒤에 옮겨지거나 지워져 빠졌습니다)` : "";
      setToast({ message: `${back ? "되돌렸습니다" : "다시 실행했습니다"}: ${result.label}${missing}`, [back ? "redo" : "undo"]: result.label, undoId: result.undoId });
    } catch (cause) {
      const message = cause instanceof Error ? cause.message : String(cause);
      // 원래 자리에 다른 파일이 생기는 등으로 막히면, 그 작업을 건너뛰고 앞의 작업을 되돌릴 수 있게 한다.
      if (message.includes(skippableMessage)) setToast({ message, error: true, action: { label: "이 작업 건너뛰기", run: () => void skipBlocked(back, undoId) } });
      else notify(message, true);
    } finally {
      reverting.current = false;
      setRevision((value) => value + 1);
    }
  }, [notify]);

  // 되돌리지 못한 작업을 목록에서 뺀다. 파일은 바꾸지 않는다.
  const skipBlocked = useCallback(async (back: boolean, undoId?: number) => {
    try {
      const result = await client.request<OperationResult>("operation", { action: back ? "skipUndo" : "skipRedo", undoId });
      const next = result.next ?? undefined, list = back ? "undo" : "redo";
      setHistory((old) => ({ ...old, [list]: next }));
      setToast({ message: `건너뛰었습니다: ${result.label}. 파일은 그대로입니다.`, [list]: next, undoId: result.undoId });
    } catch (cause) {
      notify(cause instanceof Error ? cause.message : String(cause), true);
    }
  }, [notify]);

  // 창 밖으로 끌기를 시작하지 못한 이유를 알린다.
  useEffect(() => {
    const failed = (event: Event) => notify((event as CustomEvent<string>).detail, true);
    window.addEventListener(fileDragErrorEvent, failed);
    return () => window.removeEventListener(fileDragErrorEvent, failed);
  }, [notify]);

  // 시작할 때 색인이나 연결 폴더 목록을 읽지 못한 이유. 같은 이유는 한 번만 알린다.
  const startupProblem = useRef<string>("");
  useEffect(() => {
    client.onProgress = setProgress;
    client.onError = (error) => notify(error.message, true);
    client.onUpdate = (status) => {
      const problem = status.startupError ?? status.startupNotice ?? "";
      if (problem && problem !== startupProblem.current) setToast({ message: problem.replace(/^Error: /, ""), error: true, keep: true });
      startupProblem.current = problem;
      setScanning(status.scanning);
      setProgress(status.progress);
      setIndexReady(status.ready !== false);
      const undo = status.undo ?? undefined, redo = status.redo ?? undefined;
      setHistory((old) => old.undo === undo && old.redo === redo ? old : { undo, redo });
      const version = `${status.instanceId}:${status.version}`;
      // 막 시작한 파일 작업은 대개 곧 끝난다. 반만 바뀐 목록으로 화면이 출렁이지 않게 다음 확인 때 다시 읽는다.
      if (version !== serverVersion.current && !operationJustStarted()) {
        serverVersion.current = version;
        setRoots(status.roots);
        setRevision((value) => value + 1);
      }
    };
    client
      .request<ConnectedRoot[]>("init")
      .then(async (saved) => {
        const current = saved.length || isDesktop ? saved : sampleRoots;
        setRoots(current);
        setPanes((previous) =>
          previous.map((p) => ({
            ...p,
            tabs: p.tabs.map((t) => ({
              ...t,
              history: t.history.map((loc) =>
                current.some((r) => r.id === loc.rootId) || isPlace(loc.rootId)
                  ? loc
                  : { rootId: current[0]?.id ?? "", path: "" },
              ),
            })),
          })),
        );
        if (isDesktop) {
          try {
            const access = await quickAccess("migrate", {
              favorites: readPreference("favorites", []),
              recent: readPreference("recent", []),
            });
            setFavorites(access.favorites);
            setRecent(access.recent);
            setBasket(access.basket);
          } catch (cause) {
            notify(String(cause), true);
          }
        }
        if (isDesktop && !saved.length) {
          setOnboarding(true);
          setModal("folders");
          void prepareFirstRun.current();
        }
        setReady(true);
      })
      .catch((error) =>
        notify(
          `${error.message} ${isDesktop ? "앱을 다시 실행해 주세요." : "로컬 서버 실행 상태를 확인해 주세요."}`,
          true,
        ),
      );
    return () => client.dispose();
  }, [client, notify]);

  useEffect(() => {
    if (ready) savePreference("panes", panes);
  }, [panes, ready]);
  useEffect(() => {
    savePreference("placement", placement);
    savePreference("ratio", ratio);
    savePreference("arrangement", arrangement);
    savePreference("paneRatio", paneRatio);
    savePreference("searchVisible", searchVisible);
  }, [placement, ratio, arrangement, paneRatio, searchVisible]);
  useEffect(() => {
    savePreference("favorites", favorites);
  }, [favorites]);
  useEffect(() => {
    savePreference("recent", recent);
  }, [recent]);
  useEffect(() => {
    savePreference("savedSearches", savedSearches);
  }, [savedSearches]);
  useEffect(() => {
    savePreference("savedWorkspaces", savedWorkspaces);
  }, [savedWorkspaces]);
  useEffect(() => {
    savePreference("fullPath", fullPath);
    savePreference("mode", mode);
    savePreference("defaultSearchMode", defaultMode);
    savePreference("caseSensitive", caseSensitive);
  }, [fullPath, mode, defaultMode, caseSensitive]);
  useEffect(() => {
    savePreference("searchColumns", searchColumns);
  }, [searchColumns]);
  useEffect(()=>{savePreference("searchSort",searchSort??null);},[searchSort]);
  useEffect(() => {
    if (!toast) return;
    // 열려 있는 창보다 위에 보여 준다. 새 알림마다 맨 위로 다시 올린다.
    const box = toastBox.current;
    if (box?.matches(":popover-open")) box.hidePopover();
    box?.showPopover?.();
    // 시작할 때 생긴 문제는 창이 숨은 채 시작했어도 볼 수 있게, 닫을 때까지 둔다.
    if (toast.keep) return;
    const timer = setTimeout(
      () => setToast(undefined),
      // 오류는 까닭을 읽고 단추를 고를 시간을 더 준다.
      toast.error ? (toast.undo || toast.action ? 15000 : 8000) : toast.undo || toast.redo || toast.action ? 7000 : 3500,
    );
    return () => clearTimeout(timer);
  }, [toast]);
  useEffect(() => {
    if (!layoutOpen) return;
    // 메뉴 바깥을 클릭하거나 Escape를 누르면 레이아웃 메뉴를 닫는다.
    function closeMenu(event: MouseEvent | globalThis.KeyboardEvent) {
      if (
        (event instanceof MouseEvent &&
          !layoutRef.current?.contains(event.target as Node)) ||
        (event instanceof globalThis.KeyboardEvent && event.key === "Escape")
      )
        setLayoutOpen(false);
    }
    document.addEventListener("mousedown", closeMenu);
    document.addEventListener("keydown", closeMenu);
    return () => {
      document.removeEventListener("mousedown", closeMenu);
      document.removeEventListener("keydown", closeMenu);
    };
  }, [layoutOpen]);

  useEffect(() => {
    if (!ready) return;
    let alive = true;
    const started = performance.now();
    setSearching(true);
    setSearchError("");
    const timer = setTimeout(() => {
      client
        .request<SearchResult>("search", {
          query,
          mode,
          caseSensitive,
          category,
          rootId: within?.rootId ?? scope,
          folder: within?.path ?? "",
          modifiedAfter: periodStart(period),
          searchContent: withContent,
          fullPath,
          limit: preferences.searchPageSize,
          offset:searchOffset,
          sortBy:searchSort?.key,
          descending:searchSort?.descending,
          noCorrect,
        })
        .then((data) => {
          if (!alive) return;
          measurementStart.current = started;
          if(searchOffset>0 && result.indexVersion!==undefined && data.indexVersion!==undefined && result.indexVersion!==data.indexVersion){
            setSearchPage({key:searchKey,offset:0});setSearching(false);notify("파일 목록이 변경되어 검색 결과를 다시 불러옵니다.");return;
          }
          setResult(previous=>searchOffset>0?{...data,snippets:{...previous.snippets,...data.snippets},entries:[...new Map([...previous.entries,...data.entries].map(entry=>[entry.id,entry])).values()]}:data);
          if(searchOffset===0){
            if(lastSearchCondition.current!==searchConditionKey){setSelected(undefined);setSearchSelection([]);}
            else {
              const current=new Map(data.entries.map(entry=>[entry.id,entry]));
              const renamed=renamedResult.current&&performance.now()-renamedResult.current.at<5000?data.entries.find(entry=>entry.rootId===renamedResult.current?.rootId&&entry.path===renamedResult.current?.path):undefined;
              if(renamed){
                // 이름을 바꾼 결과를 다시 고르고, 목록에서 작업 중이었다면 초점도 돌려준다.
                renamedResult.current=undefined;setSelected(renamed);setSearchSelection([renamed]);
                const focused=document.activeElement;
                setSearchCursor({token:performance.now(),id:renamed.id,focus:!focused||focused===document.body||!!focused.closest(".search-table")});
              }else{setSelected(previous=>previous?current.get(previous.id):undefined);setSearchSelection(previous=>previous.flatMap(entry=>{const updated=current.get(entry.id);return updated?[updated]:[];}));}
            }
          }
          lastSearchCondition.current=searchConditionKey;
          setSearching(false);
        })
        .catch((error) => {
          if (alive) {
            setSearching(false);
            setSearchError(error.message);
            if(searchOffset===0)setResult({ entries: [], total: 0, elapsed: 0 });
          }
        });
    }, preferences.searchDelay);
    return () => {
      alive = false;
      clearTimeout(timer);
    };
  }, [
    client,
    ready,
    query,
    category,
    scope,
    within,
    period,
    withContent,
    fullPath,
    mode,
    caseSensitive,
    revision,
    notify,
    searchSort,
    searchPage,
    searchPreferencesKey,
    noCorrect,
  ]);

  // 새 버전 확인을 켰으면 하루 한 번 GitHub 릴리스를 확인한다.
  useEffect(() => {
    if (!ready || !isDesktop || !preferences.updateCheck) return;
    if (Date.now() - readPreference<number>("updateCheckedAt", 0) < 86_400_000) return;
    savePreference("updateCheckedAt", Date.now());
    void checkUpdate()
      .then((info) => {
        if (info.newer) notify(`새 버전 ${info.latest}이(가) 있습니다. 사용자 설정의 정보에서 릴리스 페이지를 열 수 있습니다.`);
      })
      .catch(() => undefined);
  }, [ready, preferences.updateCheck, notify]);

  useLayoutEffect(() => {
    if (measurementStart.current) {
      setLatency(performance.now() - measurementStart.current);
      measurementStart.current = 0;
    }
  }, [result]);

  // 지정한 탐색창의 현재 탭 또는 새 탭에 폴더를 연다.
  const navigate = useCallback(
    (location: Location, paneId = activePane, newTab = false) => {
      setRevealTargets((previous) => ({ ...previous, [paneId]: undefined }));
      setPanes((previous) =>
        previous.map((pane) => {
          if (pane.id !== paneId) return pane;
          const active= pane.tabs.find(tab=>tab.id===pane.activeTab)??pane.tabs[0];
          const previousLocation=active.history[active.cursor];
          if (newTab || (active.locked && (previousLocation.rootId!==location.rootId||previousLocation.path!==location.path))) {
            const tab = createTab(location);
            return { ...pane, tabs: [...pane.tabs, tab], activeTab: tab.id };
          }
          return {
            ...pane,
            tabs: pane.tabs.map((tab) => {
              if (tab.id !== pane.activeTab) return tab;
              const current = tab.history[tab.cursor];
              if (
                current.rootId === location.rootId &&
                current.path === location.path
              )
                return tab;
              const history = [
                ...tab.history.slice(0, tab.cursor + 1),
                location,
              ].slice(-100);
              return { ...tab, history, cursor: history.length - 1 };
            }),
          };
        }),
      );
      setActivePane(paneId);
    },
    [activePane],
  );

  // 탐색창 개수를 변경하고 기존 창의 탭 상태를 유지한다.
  function changePaneCount(next: number) {
    const current = panes.find((p) => p.id === activePane) ?? panes[0];
    const tab =
      current.tabs.find((t) => t.id === current.activeTab) ?? current.tabs[0];
    const updated = panes.slice(0, next);
    while (updated.length < next)
      updated.push(createPane(tab.history[tab.cursor]));
    setPanes(updated);
    if (next >= 3 && arrangement === "column") setArrangement("grid");
    if (!updated.some((p) => p.id === activePane)) setActivePane(updated[0].id);
  }

  useEffect(() => {
    // 검색창·검색 결과에서 Tab은 탐색창 1 → 2 → … 목록으로, 마지막 탐색창에서는 검색창으로 돌아간다(Shift+Tab은 반대).
    // 검색 영역을 숨겼으면 탐색창끼리만 돈다.
    function cycleRegions(event: globalThis.KeyboardEvent) {
      if (event.key !== "Tab" || event.ctrlKey || event.metaKey || event.altKey || event.isComposing || event.keyCode === 229) return;
      if (document.querySelector('dialog[open],[role="menu"]')) return;
      const target = event.target instanceof HTMLElement ? event.target : undefined;
      // 목록 안 이름 입력칸의 Tab은 이름 적용에 쓴다.
      if (target?.closest(".rename-field")) return;
      const lists = [...document.querySelectorAll<HTMLElement>(".explorer-pane .file-scroll")];
      const inSearch = !!target && (target === searchInput.current || !!target.closest(".search-table .file-scroll"));
      const paneIndex = lists.findIndex((list) => !!target && list.contains(target));
      if (!inSearch && paneIndex < 0) return;
      event.preventDefault();
      const withSearch = searchVisibleRef.current ? 1 : 0;
      const count = lists.length + withSearch;
      const current = inSearch ? 0 : paneIndex + withSearch;
      const next = (current + (event.shiftKey ? -1 : 1) + count) % count;
      if (withSearch && next === 0) {
        searchInput.current?.focus();
        searchInput.current?.select();
        return;
      }
      const list = lists[next - withSearch];
      const paneId = panesRef.current[next - withSearch]?.id;
      if (paneId) setActivePane(paneId);
      (list.querySelector<HTMLElement>('.file-row[tabindex="0"]') ?? list.querySelector<HTMLElement>(".file-row") ?? list).focus();
    }
    window.addEventListener("keydown", cycleRegions, true);
    return () => window.removeEventListener("keydown", cycleRegions, true);
  }, []);

  useEffect(() => {
    // 검색창 초점, 새 탭과 탐색창 전환 단축키를 처리한다.
    function shortcuts(event: globalThis.KeyboardEvent) {
      if (
        event.defaultPrevented ||
        event.isComposing ||
        event.keyCode === 229 ||
        document.querySelector('dialog[open],[role="menu"]')
      )
        return;
      if(!event.ctrlKey&&!event.metaKey&&!event.altKey){
        if(event.key==="F1"){event.preventDefault();setModal("help");return;}
        if(event.key==="F3"){event.preventDefault();focusSearch();return;}
        // Shift+F10은 오른쪽 클릭 메뉴를 여는 키이므로 그대로 둔다.
        if(event.key==="F10"&&!event.shiftKey){event.preventDefault();focusTools();return;}
        if(event.key==="F11"){
          event.preventDefault();
          if(isDesktop)void desktopControl("fullscreen").then(setDesktop).catch(cause=>notify(String(cause),true));
          else void (document.fullscreenElement?document.exitFullscreen():document.documentElement.requestFullscreen()).catch(()=>{});
          return;
        }
      }
      if (
        (event.metaKey || event.ctrlKey) &&
        event.shiftKey &&
        event.key.toLowerCase() === "p"
      ) {
        event.preventDefault();
        setModal("commands");
      }
      // Ctrl/⌘+Shift+F는 검색 영역 보이기·숨기기, Ctrl/⌘+K·F는 검색 영역을 펼쳐 입력칸으로 간다.
      if ((event.metaKey || event.ctrlKey) && event.shiftKey && !event.altKey && event.key.toLowerCase() === "f") {
        event.preventDefault();
        toggleSearch();
        return;
      }
      if ((event.metaKey || event.ctrlKey) &&
        (event.key.toLowerCase() === "k" || (event.key.toLowerCase() === "f" && !(event.target instanceof Element && event.target.closest(".explorer-pane"))))) {
        event.preventDefault();
        focusSearch();
      }
      if (
        (event.metaKey || event.ctrlKey) &&
        !event.shiftKey &&
        event.key.toLowerCase() === "t"
      ) {
        event.preventDefault();
        const pane = panes.find((p) => p.id === activePane) ?? panes[0];
        const tab = pane.tabs.find((t) => t.id === pane.activeTab)!;
        navigate(tab.history[tab.cursor], pane.id, true);
      }
      // 글자를 입력하는 칸에서는 브라우저의 입력 되돌리기를 그대로 쓴다.
      const typing = event.target instanceof Element && !!event.target.closest('input:not([type="checkbox"]),textarea,select,[contenteditable=true]');
      const letter = event.key.toLowerCase();
      if (isDesktop && (event.metaKey || event.ctrlKey) && !event.altKey && !typing && (letter === "z" || (letter === "y" && !event.shiftKey))) {
        event.preventDefault();
        if (!event.repeat) void revertLast(letter === "z" && !event.shiftKey);
        return;
      }
      if (event.key === "F6") {
        event.preventDefault();
        const next = (panes.findIndex((p) => p.id === activePane) + (event.shiftKey ? panes.length - 1 : 1)) % panes.length;
        setActivePane(panes[next].id);
        requestAnimationFrame(() => {
          const target = document.querySelectorAll(".explorer-pane")[next];
          (target?.querySelector<HTMLElement>(".file-row.selected") ?? target?.querySelector<HTMLElement>('[role="tab"][aria-selected="true"]'))?.focus();
        });
      }
    }
    document.addEventListener("keydown", shortcuts);
    return () => document.removeEventListener("keydown", shortcuts);
  }, [panes, activePane, navigate, revertLast]);

  // 선택한 폴더를 인덱싱하고 완료된 스냅샷만 화면에 반영한다.
  // 네트워크·웹 드라이브 주소를 운영체제에 연결한 뒤 그 폴더를 색인한다.
  async function connectNetwork() {
    const target = networkTarget.trim();
    if (!target || networkBusy) return;
    setNetworkBusy(true);
    try {
      const absolutePath = await connectLocation(target);
      const done = await indexRoot({ id: "", name: absolutePath.split(/[\\/]/).filter(Boolean).pop() || absolutePath, absolutePath, count: 0, skipped: 0, lastIndexed: 0 });
      if (done) setNetworkTarget("");
    } catch (cause) {
      notify(String(cause), true);
    } finally {
      setNetworkBusy(false);
    }
  }

  // 폴더를 연결하고 색인한다. show면 탐색창에 그 폴더를 연다(처음 연결한 폴더).
  async function indexRoot(root: ConnectedRoot, show = demo || !roots.length): Promise<ConnectedRoot | undefined> {
    if (scanLock.current) {
      notify("현재 인덱싱이 끝난 뒤 다시 시도해 주세요.");
      return undefined;
    }
    scanLock.current = true;
    setScanning(true);
    setProgress({ rootId: root.id, count: 0, directory: root.name });
    try {
      const updated = await client.request<ConnectedRoot>("scan", root);
      setRoots((previous) => [
        ...previous.filter((r) => !r.demo && r.id !== updated.id),
        updated,
      ]);
      if (show) {
        setPanes((previous) =>
          previous.map((p) => ({
            ...p,
            tabs: p.tabs.map((t) => ({
              ...t,
              history: [{ rootId: updated.id, path: "" }],
              cursor: 0,
            })),
          })),
        );
        setScope("");
      }
      setRevision((v) => v + 1);
      notify(
        `${updated.name}: ${updated.count.toLocaleString()}개 항목 인덱싱 완료${updated.skipped ? ` · 제외 항목 ${updated.skipped}개` : ""}`,
      );
      return updated;
    } catch (error) {
      notify(
        error instanceof Error ? error.message : "인덱싱하지 못했습니다.",
        true,
      );
      return undefined;
    } finally {
      scanLock.current = false;
      setScanning(false);
      setProgress(undefined);
    }
  }

  // 폴더 여러 개를 차례로 연결하고 색인한다. 연결한 폴더를 돌려준다.
  async function connectFolders(paths: string[]): Promise<ConnectedRoot[]> {
    const started = Date.now();
    const connected: ConnectedRoot[] = [];
    for (const [index, path] of paths.entries()) {
      setBulkIndex({ current: index + 1, total: paths.length, started });
      const root = await indexRoot({ id: "", name: path.split(/[\\/]/).filter(Boolean).pop() || path, absolutePath: path, count: 0, skipped: 0, lastIndexed: 0 }, !roots.length && !connected.length);
      if (root) connected.push(root);
    }
    setBulkIndex(undefined);
    return connected;
  }

  // 첫 실행 때 고른 추천 폴더를 연결한다.
  async function connectSuggested() {
    const picked = suggested?.map((item) => item.path).filter((path) => suggestedPicked.includes(path));
    if (!picked?.length || scanning) return;
    setModal(null);
    const connected = await connectFolders(picked);
    setOnboarding(false);
    if (connected.length < picked.length) notify(`폴더 ${picked.length - connected.length}개를 연결하지 못했습니다. ‘폴더 관리’에서 다시 연결해 주세요.`, true);
  }

  // 화면 구성 설정마다 지금 값과, 설정 파일에서 읽은 값을 확인해 적용하는 함수
  const choice = <T extends string>(allowed: readonly T[], apply: (value: T) => void) => (value: unknown) => { if (allowed.includes(value as T)) apply(value as T); };
  const flag = (apply: (value: boolean) => void) => (value: unknown) => apply(value === true);
  const percent = (min: number, max: number, apply: (value: number) => void) => (value: unknown) => apply(Math.max(min, Math.min(max, Number(value))));
  const screen: Record<string, [unknown, (value: unknown) => void]> = {
    theme: [theme, choice(["light", "dark", "system"], setTheme)],
    density: [density, choice(["comfortable", "compact"], setDensity)],
    fileColors: [fileColors, flag(setFileColors)],
    toolbarItems: [toolbarItems, (value) => setToolbarItems(normalizeToolbar(value, knownToolbarItems, defaultToolbarItems))],
    searchVisible: [searchVisible, flag(setSearchVisible)],
    placement: [placement, choice(["left", "right", "top", "bottom"], setPlacement)],
    ratio: [ratio, percent(25, 70, setRatio)],
    arrangement: [arrangement, choice(["column", "row", "grid"], setArrangement)],
    paneRatio: [paneRatio, percent(20, 80, setPaneRatio)],
    sidebarCollapsed: [sidebarCollapsed, flag(setSidebarCollapsed)],
    searchColumns: [searchColumns, (value) => setSearchColumns(normalizeSearchColumns(value))],
    searchSort: [searchSort ?? null, (value) => setSearchSort(normalizeTableSort(value))],
    fullPath: [fullPath, flag(setFullPath)],
    caseSensitive: [caseSensitive, flag(setCaseSensitive)],
  };
  const currentSettings: Settings = {
    preferences: { ...preferences },
    desktop: { keepRunning: desktop?.keepRunning, shortcut: desktop?.shortcut, autoStart: desktop?.autoStart, startInTray: desktop?.startInTray, defaultSearchMode: defaultMode },
    screen: Object.fromEntries(Object.entries(screen).map(([key, [value]]) => [key, value])),
  };

  // 설정을 바꾼다. 적히지 않은 설정은 그대로 두고, 바꾸지 못한 설정의 이유를 돌려준다.
  async function applySettings(settings: Settings): Promise<string[]> {
    for (const [key, value] of Object.entries(settings.screen)) screen[key]?.[1](value);
    const failed = await applyStored(settings, currentSettings);
    const status = await desktopControl();
    setDesktop(status);
    if (settings.desktop.defaultSearchMode) {
      setDefaultMode(status.defaultSearchMode);
      setMode(status.defaultSearchMode);
    }
    return failed;
  }

  // 경로로 적힌 즐겨찾기를 더하고, 지금 찾을 수 없어 넣지 못한 개수를 돌려준다.
  async function addFavorites(paths: string[], known: ConnectedRoot[]): Promise<number> {
    const locations = paths.flatMap((path) => findLocation(path, known) ?? []);
    if (!locations.length) return paths.length;
    const { favorites: added } = await quickAccess("addFavorites", { locations });
    setFavorites(added);
    return paths.length - locations.filter((location) => added.some((item) => item.rootId === location.rootId && item.path === location.path)).length;
  }

  // 가져올 내용을 적용한다. 설정은 바로 바꾸고, 폴더를 차례로 연결한 뒤 즐겨찾기를 더한다.
  async function importSettings(file: SettingsFile) {
    settingsClose.current();
    const before = { settings: currentSettings, savedSearches };
    const notes = await applySettings(file);
    setSavedSearches((previous) => mergeSearches(previous, file.savedSearches));
    const connected = await connectFolders(file.folders);
    if (connected.length < file.folders.length) notes.push(`폴더 ${file.folders.length - connected.length}개를 연결하지 못했습니다.`);
    const missing = await addFavorites(file.favorites, [...roots, ...connected, ...places]).catch(() => file.favorites.length);
    if (missing) notes.push(`지금 찾을 수 없는 즐겨찾기 ${missing}개는 넣지 않았습니다.`);
    setToast({
      message: ["설정을 가져왔습니다.", ...notes].join(" "),
      error: notes.length > 0,
      action: {
        label: "되돌리기",
        run: () => {
          setSavedSearches(before.savedSearches);
          void applySettings(before.settings).then((failed) => notify(["가져오기 전 설정으로 되돌렸습니다. 연결한 폴더와 즐겨찾기는 그대로 둡니다.", ...failed].join(" "), failed.length > 0));
        },
      },
    });
  }

  // 첫 실행 준비: 부서에서 정한 폴더를 먼저, 문서·데스크톱·다운로드를 그다음으로 권한다. 부서에서 정한 화면 구성과 저장한 검색은 바로 넣는다.
  const prepareFirstRun = useRef(async () => {});
  prepareFirstRun.current = async () => {
    const [company, usual] = await Promise.all([
      readSettings(currentSettings).catch((cause) => { notify(cause instanceof Error ? cause.message : String(cause), true); return undefined; }),
      client.request<FolderState[]>("suggestedRoots").catch(() => [] as FolderState[]),
    ]);
    const folders = (company?.folders ?? []).map((folder) => ({ ...folder, company: true }));
    const list = [...folders, ...usual.filter((item) => !folders.some((folder) => folder.path === item.path))];
    setSuggested(list);
    setSuggestedPicked(list.filter((item) => item.found && !item.connected).map((item) => item.path));
    if (!company) return;
    for (const [key, value] of Object.entries(company.file.screen)) screen[key]?.[1](value);
    setSavedSearches((previous) => mergeSearches(previous, company.file.savedSearches));
    setFirstFavorites(company.file.favorites);
  };
  useEffect(() => {
    if (!firstFavorites.length || modal === "folders" || scanning || bulkIndex) return;
    setFirstFavorites([]);
    void addFavorites(firstFavorites, allRoots).catch((cause) => notify(String(cause), true));
  }, [firstFavorites, modal, scanning, bulkIndex, allRoots]);

  // 저장한 검색 조건을 되살린다. 다른 PC에서 가져온 검색은 폴더 경로로 위치를 찾는다.
  function runSavedSearch(saved: SavedSearch) {
    const folder = saved.folder ? findLocation(saved.folder, roots) : undefined;
    const known = (rootId?: string) => roots.some((root) => root.id === rootId);
    setQuery(saved.query);
    setMode(saved.mode);
    setCategory(saved.category);
    setScope(folder && !folder.path ? folder.rootId : known(saved.scope) ? saved.scope : "");
    setWithin(folder?.path ? folder : known(saved.within?.rootId) ? saved.within : undefined);
    setUnindexed(undefined);
    setPeriod(normalizePeriod(saved.period));
    setSearchContent(saved.searchContent === true);
    setFullPath(saved.fullPath);
    setCaseSensitive(saved.caseSensitive);
    if (saved.columns) setSearchColumns(normalizeSearchColumns(saved.columns));
    setSearchSort(normalizeTableSort(saved.sort));
    if (saved.folder && !folder) notify(`연결하지 않은 폴더라 모든 폴더에서 찾습니다: ${saved.folder}`);
  }

  // 서버의 실제 폴더 목록을 선택 대화상자로 연다.
  async function connectFolder() {
    if (!ready || scanning) return;
    setModal(null);
    if (isDesktop) {
      try {
        const { open } = await import("@tauri-apps/plugin-dialog");
        const selected = await open({
          directory: true,
          multiple: false,
          title: "검색할 폴더 선택",
        });
        if (selected)
          await indexRoot({
            id: "",
            name: selected.split(/[\\/]/).pop() || selected,
            absolutePath: selected,
            count: 0,
            skipped: 0,
            lastIndexed: 0,
          });
      } catch (error) {
        notify(String(error), true);
      }
      return;
    }
    setFolderPicker(true);
  }

  // 원본 파일을 건드리지 않고 폴더 연결과 캐시만 제거한다.
  async function disconnect(rootId: string) {
    if (scanning) return;
    try {
      await client.request("remove", rootId);
      const remaining = roots.filter((r) => r.id !== rootId);
      const next = remaining.length || isDesktop ? remaining : sampleRoots;
      setRoots(next);
      setPanes((previous) =>
        previous.map((p) => ({
          ...p,
          tabs: p.tabs.map((t) => ({
            ...t,
            history: t.history.map((loc) =>
              loc.rootId === rootId
                ? { rootId: next[0]?.id ?? "", path: "" }
                : loc,
            ),
          })),
        })),
      );
      setFavorites((previous) => previous.filter((f) => f.rootId !== rootId));
      setScope("");
      setWithin((previous) => previous?.rootId === rootId ? undefined : previous);
      setRevision((v) => v + 1);
      notify("폴더 연결을 해제했습니다.");
    } catch (error) {
      notify(
        error instanceof Error ? error.message : "연결을 해제하지 못했습니다.",
        true,
      );
    }
  }

  // 고른 폴더와 그 아래에서만 찾는다. 색인하지 않은 폴더면 연결해서 찾을지 묻는다.
  function searchIn(location: Location, text?: string) {
    const target = demo ? location : searchableLocation(location, roots, places);
    if (text !== undefined) setQuery(text);
    setWithin(target);
    setUnindexed(target ? undefined : location);
    focusSearch();
  }
  // 색인하지 않은 폴더를 연결하고 그 폴더에서 찾는다.
  async function connectAndSearch(location: Location) {
    const absolutePath = locationPath(places.find((place) => place.id === location.rootId), location.path);
    const name = absolutePath.split(/[\\/]/).filter(Boolean).pop() || absolutePath;
    const updated = await indexRoot({ id: "", name, absolutePath, count: 0, skipped: 0, lastIndexed: 0 });
    if (!updated) return;
    setUnindexed(undefined);
    setWithin({ rootId: updated.id, path: "" });
  }
  // 검색어는 두고 유형·폴더·기간 조건만 지운다.
  function clearConditions() {
    setCategory("all");
    setScope("");
    setWithin(undefined);
    setUnindexed(undefined);
    setPeriod("");
  }
  // 검색어 없이 최근에 수정한 문서를 최신순으로 보여 준다.
  function showRecentDocuments() {
    setQuery("");
    clearConditions();
    setCategory("document");
    setSearchSort(undefined);
    focusSearch();
  }

  // 현재 폴더의 즐겨찾기를 추가하거나 제거한다.
  function toggleFavorite(location: Location) {
    if (isDesktop) {
      void quickAccess("favorite", { location })
        .then((access) => setFavorites(access.favorites))
        .catch((cause) => notify(String(cause), true));
      return;
    }
    const exists = favorites.some(
      (f) => f.rootId === location.rootId && f.path === location.path,
    );
    setFavorites((previous) =>
      exists
        ? previous.filter(
            (f) => f.rootId !== location.rootId || f.path !== location.path,
          )
        : [
            ...previous,
            {
              ...location,
              name:
                location.path.split("/").pop() ||
                allRoots.find((r) => r.id === location.rootId)?.name ||
                "폴더",
            },
          ],
    );
    notify(exists ? "즐겨찾기에서 제거했습니다." : "즐겨찾기에 추가했습니다.");
  }

  // 검색 결과가 있는 폴더를 활성 탐색창에 연다.
  function reveal(entry: FileEntry, newTab = false, paneId = activePane) {
    navigate(
      {
        rootId: entry.rootId,
        path: entry.kind === "directory" ? entry.path : entry.parent,
      },
      paneId,
      newTab,
    );
    if (entry.kind === "file") {
      setRevealTargets((previous) => ({ ...previous, [paneId]: { ...entry } }));
    }
    if (isDesktop) {
      void quickAccess(entry.kind === "directory" ? "opened" : "query", {
        location: { rootId: entry.rootId, path: entry.path },
        query,
      }).catch((cause) => notify(String(cause), true));
    }
    if (!isDesktop && query.trim())
      setRecent((previous) =>
        [query.trim(), ...previous.filter((q) => q !== query.trim())].slice(
          0,
          5,
        ),
      );
    notify(
      `탐색창 ${panes.findIndex((p) => p.id === paneId) + 1}에서 ${entry.kind === "directory" ? entry.name : "파일 위치"}를 열었습니다.`,
    );
  }

  // 검색 항목을 선택하면 설정에 따라 활성 탐색창에서 해당 위치와 파일을 표시한다.
  function selectResult(entry: FileEntry,multi=false): void {
    setSelected(entry);
    if(!multi&&preferences.followSearchSelection)reveal(entry);
  }

  // 검색 파일은 기본 앱으로 실행하고 폴더는 활성 탐색창에서 연다.
  async function openResult(entry: FileEntry): Promise<void> {
    if (entry.kind === "directory") {
      reveal(entry);
      return;
    }
    if (roots.find((root) => root.id === entry.rootId)?.demo) {
      notify(
        "샘플 파일은 실행할 수 없습니다. 폴더를 연결해 실제 파일을 검색해 주세요.",
        true,
      );
      return;
    }
    try {
      notify(`${entry.name} 파일을 여는 중…`);
      await client.request("operation", {
        action: "open",
        entries: [{ rootId: entry.rootId, path: entry.path }],
      });
      notify(`${entry.name} 파일을 기본 앱으로 열었습니다.`);
      if (isDesktop)
        void quickAccess("opened", {
          location: { rootId: entry.rootId, path: entry.path },
          query,
        }).catch((cause) =>
          notify(
            `열기는 완료했지만 기록 저장에 실패했습니다: ${String(cause)}`,
            true,
          ),
        );
    } catch (cause) {
      notify(
        cause instanceof Error ? cause.message : "파일을 열지 못했습니다.",
        true,
      );
    }
  }

  useEffect(() => {
    if (!isDesktop) return;
    let disposed = false;
    let remove: (() => void) | undefined;
    // 빠른 검색창이 전달한 위치를 메인 탐색창에 표시한다.
    async function connectQuickReveal() {
      const { listen } = await import("@tauri-apps/api/event");
      const unlisten = await listen<FileEntry>("ed-quick-reveal", (event) => {
        const entry = event.payload;
        navigate({
          rootId: entry.rootId,
          path: entry.kind === "directory" ? entry.path : entry.parent,
        });
        if (entry.kind === "file")
          setRevealTargets((previous) => ({
            ...previous,
            [activePane]: entry,
          }));
      });
      // 나란히 열기: 활성 탐색창은 그대로 두고 옆 탐색창(하나뿐이면 새로 나눈 창)에서 연다.
      const unlistenSplit = await listen<FileEntry>("ed-quick-reveal-split", (event) => {
        const entry = event.payload;
        const location = { rootId: entry.rootId, path: entry.kind === "directory" ? entry.path : entry.parent };
        const current = panesRef.current;
        let target: string;
        if (current.length < 2) {
          const pane = createPane(location);
          target = pane.id;
          setPanes((previous) => [...previous, pane]);
        } else {
          const index = current.findIndex((pane) => pane.id === activePane);
          target = current[(index + 1) % current.length].id;
          navigate(location, target);
        }
        setActivePane(target);
        if (entry.kind === "file")
          setRevealTargets((previous) => ({ ...previous, [target]: entry }));
      });
      if (disposed) {
        unlisten();
        unlistenSplit();
      } else
        remove = () => {
          unlisten();
          unlistenSplit();
        };
    }
    void connectQuickReveal().catch((cause) => notify(String(cause), true));
    return () => {
      disposed = true;
      remove?.();
    };
  }, [navigate, activePane, notify]);

  // 찾은 명령을 현재 활성 탐색창의 선택 항목에 전달한다.
  function runTool(action: ToolRequest["action"], entry?: FileEntry): void {
    if (entry) {
      navigate({ rootId: entry.rootId, path: entry.parent }, activePane);
      setRevealTargets((previous) => ({ ...previous, [activePane]: entry }));
    }
    setToolRequest({
      action,
      entry,
      id: performance.now(),
      paneId: activePane,
    });
  }

  // 백그라운드 인코딩·디코딩이 끝나면 목록을 다시 읽어 결과 파일을 보여 준다.
  const finishJob=useCallback((job:CodecJob)=>{
    if(job.state==="done"){
      setRevision(value=>value+1);
      if(job.undo){finished.current={label:job.undo,undoId:job.undoId??undefined,at:performance.now()};setHistory({undo:job.undo});}
      notify(`UU ${job.kind==="uuencode"?"인코딩":"디코딩"} 완료: ${job.name}`);
    }
    else if(job.state==="error")notify(job.message??"작업에 실패했습니다.",true);
  },[]);

  function runSearchTool(action:ToolRequest["action"]):void {
    if(action==="selectAll"){setSearchSelection(result.entries);return;}
    if(action==="invertSelection"){const ids=new Set(searchSelection.map(entry=>entry.id));setSearchSelection(result.entries.filter(entry=>!ids.has(entry.id)));return;}
    if(["copy","cut","paste","rename","batchRename","trash","duplicate","nextVersion","zip","unzip","properties","hash","preview","resizeImages","ocr","reveal","open","uuencode","uudecode",...fileTools].includes(action)){
      setSearchTool({action,id:performance.now()});return;
    }
    if(action==="copyOtherPane"||action==="moveOtherPane"){
      const target=panes.find(pane=>pane.id!==activePane);if(target)setSearchTransfer({action:action==="copyOtherPane"?"copy":"move",paneId:target.id});return;
    }
    if(["copyName","copyPath","copyRelativePath","copyMarkdown"].includes(action)){
      const content=searchSelection.map(entry=>{
        const path=locationPath(roots.find(root=>root.id===entry.rootId),entry.path);
        return action==="copyName"?entry.name:action==="copyRelativePath"?entry.path:action==="copyMarkdown"?`[${entry.name.replace(/([\\\[\]])/g,"\\$1")}](${fileUri(path)})`:path;
      }).join("\n");
      void writeClipboard(content).then(()=>notify(`${searchSelection.length}개 항목을 복사했습니다.`)).catch(cause=>notify(String(cause),true));return;
    }
    if(action==="exportList"){void exportEntries(searchSelection,roots).then(saved=>{if(saved)notify(`목록 ${searchSelection.length.toLocaleString()}개를 저장했습니다.`);}).catch(cause=>notify(String(cause),true));return;}
    if(action==="refresh"){setRevision(value=>value+1);return;}
    const entry=searchSelection[0];
    if(action==="searchHere"){if(entry)searchIn({rootId:entry.rootId,path:entry.path});return;}
    if(entry)runTool(action,entry);
  }

  // 고른 항목을 모음에 담거나 다른 앱·메일로 보낸다. 탐색창과 검색 결과가 함께 쓴다.
  async function runFileTool(action: FileTool, entries: FileEntry[]) {
    const locations = entries.map(({ rootId, path }) => ({ rootId, path }));
    const single = entries.length === 1 ? entries[0] : undefined;
    try {
      if (action === "collect") {
        const access = await quickAccess("collect", { locations });
        const added = access.basket.length - basket.length;
        setBasket(access.basket);
        setToast({
          message: added > 0 ? `${added}개를 모음에 담았습니다. 모두 ${access.basket.length}개입니다.` : "이미 모음에 담긴 항목입니다.",
          action: { label: "모음 열기", run: () => setModal("basket") },
        });
      } else if (action === "versions") {
        if (single) setVersionsOf(single);
        else notify("버전을 볼 항목 하나를 선택해 주세요.", true);
      } else if (action === "openWith") {
        if (single?.kind !== "file") notify("다른 앱으로 열 파일 하나를 선택해 주세요.", true);
        else if (isMac) setAppChoice({ entry: single, apps: await client.request<AppChoice[]>("openWithApps", locations[0]) });
        else await openWithApp(single);
      } else if (action === "sendZip") {
        setToast({ message: "압축하고 있습니다…" });
        notify(`‘${await zipToClipboard(locations)}’을(를) 복사했습니다. 메일·메신저 창에 붙여넣어 보내세요.`);
      } else {
        const formats = await Promise.all(locations.map((location) => client.request<{ quoted: string; url: string; network?: string }>("quickPathFormats", location)));
        const lines = formats.map((format) => (action === "copyQuotedPath" ? format.quoted : action === "copyFileUrl" ? format.url : format.network));
        if (lines.some((line) => !line)) throw new Error("네트워크 드라이브에 있는 항목이 아니어서 서버 주소가 없습니다.");
        await writeClipboard(lines.join("\n"));
        notify(`${action === "copyQuotedPath" ? "따옴표로 감싼 경로" : action === "copyFileUrl" ? "file:// 주소" : "네트워크 경로"} ${lines.length}개를 텍스트로 복사했습니다.`);
      }
    } catch (cause) {
      notify(String(cause), true);
    }
  }
  // 고른 항목의 Windows 탐색기 메뉴를 연다. 이름 바꾸기·압축처럼 파일이 달라지는 명령이 있어 목록을 다시 읽는다.
  async function openWindowsMenu(locations: Location[], point: { x: number; y: number }) {
    try {
      if (!(await windowsFileMenu(locations, point))) return;
      const refresh = () => setRevision((value) => value + 1);
      refresh();
      // 압축 프로그램처럼 메뉴가 닫힌 뒤에 끝나는 일도 보이게 한 번 더 읽는다.
      setTimeout(refresh, 2000);
    } catch (cause) {
      notify(String(cause), true);
    }
  }
  // 고른 앱(Windows는 운영체제의 연결 프로그램 창)으로 파일을 열고 사용 기록에 남긴다.
  async function openWithApp(entry: FileEntry, app?: string) {
    const location = { rootId: entry.rootId, path: entry.path };
    try {
      await openWith(location, app);
      await quickAccess("opened", { location });
    } catch (cause) {
      notify(String(cause), true);
    }
  }

  // 분석 결과를 현재 인덱스 항목과 연결해 활성 탐색창에서 표시한다.
  async function revealLocation(location: Location, open = false) {
    try {
      const parent = location.path.split("/").slice(0, -1).join("/");
      const entries = await client.request<FileEntry[]>("list", {
        rootId: location.rootId,
        path: parent,
      });
      const entry = entries.find((entry) => entry.path === location.path);
      if (entry) {
        if (open) await openResult(entry);
        else reveal(entry);
      } else
        notify("파일 위치가 바뀌었습니다. 목록을 새로고침해 주세요.", true);
    } catch (cause) {
      notify(String(cause), true);
    }
  }

  // 검색 조건 또는 탐색창 조합을 이름을 붙여 저장한다.
  function savePreset() {
    const name = presetName.trim().slice(0, 80);
    if (!name) return;
    if (modal === "saveSearch")
      setSavedSearches((previous) =>
        [
          ...previous,
          {
            id: crypto.randomUUID(),
            name,
            query,
            mode,
            category,
            scope,
            fullPath,
            caseSensitive,
            columns:[...searchColumns],
            sort:searchSort,
            within,
            period,
            searchContent,
          },
        ].slice(-30),
      );
    else
      setSavedWorkspaces((previous) =>
        [
          ...previous,
          {
            id: crypto.randomUUID(),
            name,
            panes,
            placement,
            ratio,
            paneRatio,
            arrangement,
            searchVisible,
          },
        ].slice(-20),
      );
    setModal(null);
    notify("저장했습니다. 사이드바에서 다시 열 수 있습니다.");
  }

  // 저장된 폴더 조합을 복원하고 연결 해제된 위치는 현재 연결 폴더로 바꾼다.
  function restoreWorkspace(workspace: SavedWorkspace) {
    const restored = workspace.panes.map((pane) => ({
      ...pane,
      tabs: pane.tabs.map((tab) => ({
        ...tab,
        history: tab.history.map((location) =>
          roots.some((root) => root.id === location.rootId) || isPlace(location.rootId)
            ? location
            : { rootId: roots[0]?.id ?? "", path: "" },
        ),
      })),
    }));
    setPanes(restored);
    setActivePane(restored[0].id);
    setPlacement(workspace.placement);
    setRatio(workspace.ratio);
    setPaneRatio(workspace.paneRatio);
    setArrangement(workspace.arrangement);
    setSearchVisible(workspace.searchVisible !== false);
    notify(`${workspace.name} 작업 공간을 열었습니다.`);
  }

  // 현재 표시된 검색 결과만 내보내고 결과 제한을 알린다.
  async function exportResults() {
    try {
      if (await exportEntries(result.entries, roots))
        notify(
          `불러온 ${result.entries.length.toLocaleString()}개 결과를 저장했습니다.${result.total > result.entries.length ? ` 전체 ${result.total.toLocaleString()}개 중 일부입니다.` : ""}`,
        );
    } catch (cause) {
      notify(String(cause), true);
    }
  }

  const quickCommands: QuickCommand[] = [
    {
      id: "search",
      title: "파일 검색으로 이동",
      detail: "검색어 입력 · Ctrl/⌘ K",
      keywords: "search find",
      run: focusSearch,
    },
    {
      id: "search-toggle",
      title: searchVisible ? "검색 영역 숨기기" : "검색 영역 보이기",
      detail: "탐색창을 넓게 쓰기 · Ctrl/⌘ Shift F",
      keywords: "search panel toggle hide show 검색창",
      run: toggleSearch,
    },
    {
      id: "focus-tools",
      title: "단추로 이동",
      detail: "정렬·보기·위쪽 도구를 키보드로 쓰기 · F10",
      keywords: "focus toolbar button keyboard 키보드 초점 사이드바",
      run: focusTools,
    },
    {
      id: "search-here",
      title: "지금 보는 폴더에서 찾기",
      detail: "활성 탐색창의 폴더와 그 아래에서만 찾기",
      keywords: "search here folder below 하위 폴더 안에서",
      run: () => searchIn(activeLocation),
    },
    {
      id: "recent-documents",
      title: "최근 문서 보기",
      detail: "최근에 수정한 한글·오피스·PDF 문서를 최신순으로",
      keywords: "recent documents modified",
      run: showRecentDocuments,
    },
    {
      id: "connect",
      title: "폴더 연결",
      detail: "검색할 로컬 폴더 추가",
      keywords: "folder index",
      run: connectFolder,
    },
    {
      id: "settings",
      title: "검색 설정",
      detail: "전체 경로 검색과 설정",
      run: () => setModal("settings"),
    },
    ...(isDesktop ? [
      { id: "undo", title: "파일 작업 실행 취소", detail: history.undo ?? "되돌릴 작업 없음", keywords: "undo 되돌리기 취소", run: () => void revertLast(true) },
      { id: "redo", title: "파일 작업 다시 실행", detail: history.redo ?? "다시 실행할 작업 없음", keywords: "redo 다시", run: () => void revertLast(false) },
      { id: "basket", title: "모음 열기", detail: basket.length ? `담은 항목 ${basket.length}개를 한 번에 보내거나 모으기` : "여러 폴더의 파일을 담아 한 번에 처리", keywords: "basket 담은 파일 묶음", run: () => setModal("basket") },
    ] : []),
    ...panes.map((pane, index) => ({
      id: `pane-${index + 1}`,
      title: `탐색창 ${index + 1} 활성화`,
      detail:
        activePane === pane.id
          ? "현재 활성 탐색창"
          : "검색 위치를 표시할 탐색창 선택",
      keywords: "pane active",
      run: () => setActivePane(pane.id),
    })),
    ...(
      [
        ["batchRename", "일괄 이름 변경", "rename PowerRename"],
        ["preview", "빠른 미리보기", "peek preview Space"],
        ["resizeImages", "이미지 크기 변경", "image resize 사진 축소"],
        ["ocr", "이미지 텍스트 추출 · OCR", "text extract 문자 인식"],
        ["open", "기본 앱으로 파일 실행", "open run launch"],
        ["reveal", "Finder / 탐색기에서 보기", "reveal"],
        ["trashList", "앱 휴지통 · 복원", "trash restore 삭제 복원"],
        ["duplicate", "같은 폴더에 복제", "duplicate copy 사본"],
        ["stats", "폴더 용량 분석", "space storage 디스크"],
        ["duplicates", "중복 파일 찾기", "duplicate hash 동일"],
        ["compare", "두 탐색창 폴더 비교", "compare diff 차이"],
        ["mkfile", "새 텍스트 파일", "new text file"],
        ["copyOtherPane", "다른 탐색창으로 복사", "copy pane"],
        ["terminal", "현재 폴더에서 터미널 열기", "terminal cmd"],
        ["collect", "모음에 담기", "basket collect"],
        ["sendZip", "압축해서 복사 (메일 첨부용)", "zip mail 메신저"],
        ["versions", "버전 모아 보기", "version latest 최신 최종"],
        ["nextVersion", "새 버전으로 복제", "version up 버전 올리기"],
        ["mkdirs", "여러 폴더 만들기", "folders excel 엑셀 목록 폴더 구조"],
        ["openWith", "다른 앱으로 열기", "open with 연결 프로그램"],
      ] as const
    )
      .filter(([action]) => (supportsOCR || action !== "ocr") && (isDesktop || !(action === "nextVersion" || action === "mkdirs" || fileTools.includes(action))))
      .map(([action, title, keywords]) => ({
        id: action,
        title,
        keywords,
        detail: `활성 탐색창 ${panes.findIndex((pane) => pane.id === activePane) + 1}의 선택 항목`,
        run: () => runTool(action),
      })),
  ];

  // 상단 편의 아이콘으로 고를 수 있는 기능. 활성 탐색창(선택 항목)을 기준으로 실행한다.
  const toolbarActions: ToolbarAction[] = [
    { id: "newTab", label: "새 탭", icon: Plus, detail: "활성 탐색창 · Ctrl/⌘ T", run: () => { const pane = panes.find((p) => p.id === activePane) ?? panes[0]; const tab = pane.tabs.find((t) => t.id === pane.activeTab) ?? pane.tabs[0]; navigate(tab.history[tab.cursor], pane.id, true); } },
    { id: "newFolder", label: "새 폴더", icon: FolderPlus, detail: "Ctrl/⌘ Shift N", run: () => runTool("mkdir") },
    { id: "refresh", label: "새로 고침", icon: RefreshCw, detail: "활성 탐색창 목록", run: () => runTool("refresh") },
    ...(isDesktop ? [
      { id: "undo", label: "실행 취소", icon: Undo2, detail: `${history.undo ?? "되돌릴 작업 없음"} · Ctrl/⌘ Z`, run: () => void revertLast(true) },
      { id: "redo", label: "다시 실행", icon: Redo2, detail: `${history.redo ?? "다시 실행할 작업 없음"} · ${isMac ? "⌘⇧Z" : "Ctrl Y"}`, run: () => void revertLast(false) },
    ] : []),
    { id: "clipboard", label: "클립보드 이력", icon: ClipboardList, run: () => { setToolsTab("clipboard"); setModal("tools"); } },
    { id: "uuencode", label: "UU 인코딩", icon: Binary, detail: "선택한 파일·폴더 → .uue", run: () => runTool("uuencode") },
    { id: "uudecode", label: "UU 디코딩", icon: FileOutput, detail: "선택한 .uue → 원래 파일", run: () => runTool("uudecode") },
    ...(isDesktop ? [{ id: "home", label: "홈 폴더 열기", icon: Home, detail: "색인 없이 탐색", run: () => navigate({ rootId: "pc:home", path: "" }) }] : []),
    { id: "hidden", label: "숨김 파일 표시 전환", icon: Eye, detail: "Ctrl/⌘ Shift .", run: () => runTool("toggleHidden") },
    { id: "copyOtherPane", label: "다른 탐색창으로 복사", icon: Copy, detail: "선택 항목", run: () => runTool("copyOtherPane") },
    { id: "compare", label: "두 탐색창 폴더 비교", icon: GitCompareArrows, run: () => runTool("compare") },
    { id: "stats", label: "폴더 용량 분석", icon: PieChart, run: () => runTool("stats") },
    { id: "duplicates", label: "중복 파일 찾기", icon: Files, run: () => runTool("duplicates") },
    { id: "batchRename", label: "일괄 이름 변경", icon: TextCursorInput, detail: "선택 항목", run: () => runTool("batchRename") },
    { id: "terminal", label: "터미널 열기", icon: SquareTerminal, detail: "현재 폴더", run: () => runTool("terminal") },
    { id: "trashList", label: "앱 휴지통·복원", icon: Trash2, run: () => runTool("trashList") },
    ...(isDesktop ? [
      { id: "basket", label: "모음", icon: Package, detail: `담은 항목 ${basket.length}개`, run: () => setModal("basket") },
      { id: "versions", label: "버전 모아 보기", icon: Layers, detail: "선택한 문서", run: () => runTool("versions") },
      { id: "mkdirs", label: "여러 폴더 만들기", icon: FolderTree, detail: "엑셀·메모의 목록으로", run: () => runTool("mkdirs") },
    ] : []),
    ...(isDesktop ? [{ id: "quickSearch", label: "빠른 검색 창", icon: ScanSearch, run: () => void desktopControl("quick").catch((cause) => notify(String(cause), true)) }] : []),
    { id: "palette", label: "명령 찾기", icon: Command, detail: "Ctrl/⌘ Shift P", run: () => setModal("commands") },
  ];
  const workspaceStyle = { "--search-size": `${ratio}%` } as CSSProperties;
  const searchToggleKey = /Mac/.test(navigator.platform) ? "⌘⇧F" : "Ctrl+Shift+F";
  const SearchCloseIcon = { left: PanelLeftClose, right: PanelRightClose, top: PanelTopClose, bottom: PanelBottomClose }[placement];
  const paneStyle: CSSProperties =
    panes.length === 2 && arrangement !== "grid"
      ? arrangement === "column"
        ? {
            gridTemplateRows: `minmax(0, ${paneRatio}fr) 10px minmax(0, ${100 - paneRatio}fr)`,
          }
        : {
            gridTemplateColumns: `minmax(0, ${paneRatio}fr) 10px minmax(0, ${100 - paneRatio}fr)`,
          }
      : {};

  return (
    <div className={`app-shell ${sidebarCollapsed ? "sidebar-collapsed" : ""}`} data-file-colors={fileColors}>
      <header className="app-header">
        <button className="icon-button sidebar-toggle" aria-label={sidebarCollapsed ? "사이드바 펼치기" : "사이드바 접기"} aria-expanded={!sidebarCollapsed} aria-controls="workspace-sidebar" title={sidebarCollapsed ? "사이드바 펼치기" : "사이드바 접기"} onClick={() => setSidebarCollapsed(!sidebarCollapsed)}><PanelLeft size={17} /></button>
        <a
          className="brand"
          href="#"
          onClick={(e) => {
            e.preventDefault();
            focusSearch();
          }}
          aria-label="Every Directory 홈"
        >
          <span className="brand-mark">
            <FolderOpen size={18} strokeWidth={1.7} />
          </span>
          <span>
            Every <span className="brand-light">Directory</span>
          </span>
        </a>
        <div className="workspace-actions" role="toolbar" aria-label="작업 공간 도구">
          <button
            className={`search-toggle${searchVisible ? " on" : ""}`}
            aria-label="검색 영역"
            aria-pressed={searchVisible}
            aria-controls="search-panel"
            aria-keyshortcuts="Control+Shift+F Meta+Shift+F"
            title={`${searchVisible ? "검색 영역 숨기기" : "검색 영역 보이기"} · ${searchToggleKey}`}
            onClick={toggleSearch}
          >
            <Search size={15} strokeWidth={2.2} />
            <span className="search-toggle-label">검색</span>
            <span className="search-toggle-switch" aria-hidden="true"><i /></span>
          </button>
          <span className="toolbar-divider" aria-hidden="true" />
          <button
            className="button secondary toolbox-trigger"
            title="도구" aria-label="도구 열기"
            onClick={() => setModal("tools")}
          >
            <Wrench size={15} />
            <span className="toolbar-label">도구</span>
          </button>
          <div className="layout-control" ref={layoutRef}>
            <button
              className={`button secondary layout-button ${layoutOpen ? "pressed" : ""}`}
              onClick={() => setLayoutOpen(!layoutOpen)}
              aria-label="레이아웃" title="레이아웃"
              aria-expanded={layoutOpen}
            >
              <SlidersHorizontal size={14} />
              <span className="toolbar-label">레이아웃</span>
              <ChevronDown size={12} />
            </button>
            {layoutOpen && (
              <div className="layout-popover">
                <div className="popover-heading">나에게 맞는 작업 공간</div>
                <label className="layout-search-visible">
                  <span>검색 영역 표시<small>{searchToggleKey}</small></span>
                  <input
                    type="checkbox"
                    className="toggle"
                    aria-label="검색 영역 표시"
                    checked={searchVisible}
                    onChange={(e) => (e.target.checked ? setSearchVisible(true) : hideSearch())}
                  />
                </label>
                <p>검색 영역 위치</p>
                <div className="placement-options">
                  {(
                    [
                      { id: "left", name: "왼쪽", icon: PanelLeft },
                      { id: "right", name: "오른쪽", icon: PanelRight },
                      { id: "top", name: "위쪽", icon: PanelTop },
                      { id: "bottom", name: "아래쪽", icon: PanelBottom },
                    ] as const
                  ).map(({ id, name, icon: Icon }) => (
                    <button
                      key={id}
                      className={placement === id ? "selected" : ""}
                      onClick={() => setPlacement(id)}
                      aria-pressed={placement === id}
                    >
                      <Icon size={25} strokeWidth={1.4} />
                      <span>{name}</span>
                    </button>
                  ))}
                </div>
                <p>탐색창 배치</p>
                <div className="arrangement-options">
                  {(
                    [
                      { id: "column", name: "위아래" },
                      { id: "row", name: "좌우" },
                      { id: "grid", name: "격자" },
                    ] as const
                  ).map((a) => (
                    <button
                      key={a.id}
                      className={arrangement === a.id ? "selected" : ""}
                      onClick={() => setArrangement(a.id)}
                    >
                      {a.name}
                    </button>
                  ))}
                </div>
                <label className="ratio-label">
                  검색 영역 비율 <span>{Math.round(ratio)}%</span>
                  <input
                    aria-label="검색 영역 비율"
                    type="range"
                    min="25"
                    max="70"
                    value={ratio}
                    onChange={(e) => setRatio(Number(e.target.value))}
                  />
                </label>
                <button
                  className="reset-layout"
                  onClick={() => {
                    setPlacement("left");
                    setRatio(43);
                    setArrangement("column");
                    setPaneRatio(50);
                    setSearchVisible(true);
                    changePaneCount(2);
                  }}
                >
                  기본 레이아웃으로 돌아가기
                  <RefreshCw size={12} />
                </button>
              </div>
            )}
          </div>
          <label className="pane-count-control">
            <Grid2X2 size={14} />
            <select
              aria-label="탐색창 개수"
              value={panes.length}
              onChange={(e) => changePaneCount(Number(e.target.value))}
            >
              {[1, 2, 3, 4].map((n) => (
                <option key={n} value={n}>
                  탐색창 {n}개
                </option>
              ))}
            </select>
            <ChevronDown size={12} />
          </label>
          <QuickToolbar actions={toolbarActions} items={toolbarItems} defaults={defaultToolbarItems}
            onChange={(items) => { setToolbarItems(items); savePreference("toolbarItems", items); }} />
          <button
            className="button primary connect-folder-button"
            aria-label="폴더 연결" title={!ready ? "검색 엔진 준비 중" : scanning ? "인덱싱 중" : "폴더 연결"}
            disabled={scanning || !ready}
            onClick={() => void connectFolder()}
          >
            {scanning ? (
              <LoaderCircle size={15} className="spin" />
            ) : (
              <FolderPlus size={15} />
            )}
            <span className="toolbar-label">{scanning ? "인덱싱 중" : "폴더 연결"}</span>
            <Plus size={13} className="connect-plus" />
          </button>
        </div>
        <div className="header-actions">
          <button className="command-trigger icon-button" aria-label="명령 찾기" title={`명령 찾기 · ${/Mac/.test(navigator.platform) ? "⌘⇧P" : "Ctrl+Shift+P"}`} onClick={() => setModal("commands")}><Command size={17} /></button>
          {isDesktop && (
            <button
              className="icon-button"
              aria-label="빠른 파일 검색 열기"
              title="빠른 검색 창 열기 · 작은 별도 창"
              onClick={() =>
                void desktopControl("quick").catch((cause) =>
                  notify(String(cause), true),
                )
              }
            >
              <ScanSearch size={18} />
            </button>
          )}

          {isDesktop && (
            <button
              className="icon-button"
              aria-label="트레이로 숨기기"
              title="트레이로 숨기기 · 검색·감시는 계속 실행"
              onClick={() =>
                void desktopControl("hide").catch((cause) =>
                  notify(String(cause), true),
                )
              }
            >
              <PanelBottomClose size={18} />
            </button>
          )}
          <button
            className="icon-button theme-button"
            aria-label={
              effectiveTheme === "dark"
                ? "라이트 테마로 전환"
                : "다크 테마로 전환"
            }
            title="화면 테마 전환"
            onClick={() =>
              setTheme(effectiveTheme === "dark" ? "light" : "dark")
            }
          >
            {effectiveTheme === "dark" ? <Sun size={18} /> : <Moon size={18} />}
          </button>

          <button
            className="icon-button"
            aria-label="도움말"
            title="도움말과 단축키"
            onClick={() => setModal("help")}
          >
            <CircleHelp size={18} />
          </button>
          <button
            className="icon-button"
            aria-label="설정"
            title="설정"
            onClick={() => setModal("settings")}
          >
            <Settings2 size={18} />
          </button>
        </div>
      </header>

      <div className="app-body">
        <aside className="sidebar" id="workspace-sidebar" inert={sidebarCollapsed}>
          <span className="sidebar-label">내 파일</span>
          <button
            className="sidebar-nav current"
            onClick={() => {
              setQuery("");
              clearConditions();
              focusSearch();
            }}
          >
            <LayoutPanelLeft size={18} />
            검색 및 탐색
          </button>
          <button className="sidebar-nav" title="최근에 수정한 한글·오피스·PDF 문서를 최신순으로 봅니다" onClick={showRecentDocuments}>
            <FolderClock size={17} />
            최근 문서
          </button>
          {isDesktop && (
            <button className="sidebar-nav" title="여러 폴더에서 담아 둔 항목을 한 번에 보내거나 한 폴더로 모읍니다" onClick={() => setModal("basket")}>
              <Package size={17} />
              모음
              {basket.length > 0 && <span className="nav-count">{basket.length}</span>}
            </button>
          )}
          <button className="sidebar-nav" onClick={() => setModal("folders")}>
            <Database size={17} />
            인덱스 관리
            {!demo && <span className="nav-count">{roots.length}</span>}
          </button>
          <button className="sidebar-nav" onClick={() => setModal("tools")}>
            <Wrench size={17} />
            도구<span className="nav-count">2</span>
          </button>

          <div className="sidebar-section-title">
            <span>즐겨찾기</span>
            <Star size={12} />
          </div>
          <div className="favorite-list">
            {favorites
              .filter((f) => allRoots.some((r) => r.id === f.rootId))
              .map((f) => (
                <button
                  key={`${f.rootId}:${f.path}`}
                  className="sidebar-folder"
                  onClick={() =>
                    f.kind === "file"
                      ? void revealLocation(f, true)
                      : navigate(f)
                  }
                >
                  {f.kind === "file" ? (
                    <FileText size={15} />
                  ) : (
                    <Folder size={15} />
                  )}
                  <span>{f.name}</span>
                  <ChevronRight size={11} />
                </button>
              ))}
            {!favorites.some((f) => allRoots.some((r) => r.id === f.rootId)) && (
              <p className="sidebar-empty">
                탐색창의 ☆ 버튼으로
                <br />
                자주 쓰는 파일·폴더를 추가하세요.
              </p>
            )}
          </div>

          <div className="sidebar-section-title">
            <span>{demo ? "샘플 폴더" : "연결된 폴더"}</span>
            <button
              className="icon-button"
              title="폴더 연결"
              aria-label="사이드바에서 폴더 연결"
              disabled={scanning || !ready}
              onClick={() => void connectFolder()}
            >
              <Plus size={14} />
            </button>
          </div>
          {roots.map((root) => (
            <button
              key={root.id}
              className="sidebar-folder root-folder"
              title={`${root.name} · ${root.count.toLocaleString()}개 항목`}
              onClick={() => navigate({ rootId: root.id, path: "" })}
            >
              <HardDrive size={15} />
              <span>{root.name}</span>
              <i />
            </button>
          ))}
          <button
            className="add-folder-link"
            disabled={scanning || !ready}
            onClick={() => void connectFolder()}
          >
            <Plus size={13} />
            폴더 연결하기
          </button>
          {places.length > 0 && (
            <>
              <div className="sidebar-section-title">
                <span title="색인하지 않고 탐색창에서 바로 여는 위치입니다. 검색 대상은 아닙니다.">이 PC</span>
              </div>
              {places.map((place) => (
                <button
                  key={place.id}
                  className="sidebar-folder place-folder"
                  title={`${displayPath(place.absolutePath ?? "")} · 탐색만(검색 제외)`}
                  onClick={() => navigate({ rootId: place.id, path: "" })}
                >
                  {place.id === "pc:home" ? <Home size={15} /> : <HardDrive size={15} />}
                  <span>{place.name}</span>
                </button>
              ))}
            </>
          )}

          {recent.length > 0 && (
            <>
              <div className="sidebar-section-title">
                <span>최근 검색</span>
                <History size={13} />
              </div>
              {recent.slice(0, 8).map((q) => (
                <button
                  key={q}
                  className="sidebar-folder recent-query"
                  onClick={() => setQuery(q)}
                >
                  <Search size={14} />
                  <span>{q}</span>
                </button>
              ))}
            </>
          )}
          <div className="sidebar-section-title">
            <span>저장한 검색</span>
            <button
              className="icon-button"
              aria-label="현재 검색 저장"
              title="현재 검색 저장"
              onClick={() => {
                setPresetName(query);
                setModal("saveSearch");
              }}
            >
              <Plus size={13} />
            </button>
          </div>
          {savedSearches.map((saved) => (
            <div className="saved-preset" key={saved.id}>
              <button
                className="sidebar-folder"
                title={saved.query}
                onClick={() => runSavedSearch(saved)}
              >
                <Search size={13} />
                <span>{saved.name}</span>
              </button>
              <button
                className="preset-remove"
                aria-label={`${saved.name} 검색 저장 해제`}
                onClick={() =>
                  setSavedSearches((previous) =>
                    previous.filter((item) => item.id !== saved.id),
                  )
                }
              >
                <X size={11} />
              </button>
            </div>
          ))}
          <div className="sidebar-section-title">
            <span>작업 공간</span>
            <button
              className="icon-button"
              aria-label="현재 작업 공간 저장"
              title="탭과 창 배치 저장"
              onClick={() => {
                setPresetName("내 작업 공간");
                setModal("saveWorkspace");
              }}
            >
              <Plus size={13} />
            </button>
          </div>
          {savedWorkspaces.map((saved) => (
            <div className="saved-preset" key={saved.id}>
              <button
                className="sidebar-folder"
                onClick={() => restoreWorkspace(saved)}
              >
                <Grid2X2 size={13} />
                <span>{saved.name}</span>
              </button>
              <button
                className="preset-remove"
                aria-label={`${saved.name} 작업 공간 저장 해제`}
                onClick={() =>
                  setSavedWorkspaces((previous) =>
                    previous.filter((item) => item.id !== saved.id),
                  )
                }
              >
                <X size={11} />
              </button>
            </div>
          ))}
          <div className="sidebar-bottom">
            <div className="local-index-note">
              <HardDrive size={14} />
              <span>
                <small>검색 가능한 파일·폴더</small>
                <strong>{count.toLocaleString()}</strong>
                <small>
                  <i className="connection-dot" />
                  로컬에 안전하게 저장
                </small>
              </span>
            </div>
            <button className="keyboard-link" onClick={() => setModal("help")}>
              <Keyboard size={15} />
              단축키 안내<span>{/Mac/.test(navigator.platform) ? "⌘ K" : "Ctrl+K"}</span>
            </button>
          </div>
        </aside>

        <main className="main-area">

          {(demo || (ready && !roots.length)) && (
            <div className="demo-banner">
              <span className="banner-icon">
                <FolderOpen size={15} />
              </span>
              <span>
                <strong>
                  {demo
                    ? "샘플 파일을 표시하고 있습니다."
                    : "검색할 폴더를 연결하세요."}
                </strong>{" "}
                {demo
                  ? "검색할 폴더를 연결해 시작하세요."
                  : "연결한 폴더의 실제 파일을 검색하고 기본 앱으로 열 수 있습니다."}
              </span>
              <button disabled={!ready} onClick={() => void connectFolder()}>
                내 폴더 연결
                <ArrowUpRight size={13} />
              </button>
            </div>
          )}
          {scanning && (
            <div className="index-banner">
              <LoaderCircle className="spin" size={14} />
              <strong>폴더를 인덱싱하고 있습니다{bulkIndex ? ` (${bulkIndex.current}/${bulkIndex.total})` : ""}</strong>
              <span>
                {progress?.count.toLocaleString() ?? 0}개 발견 ·{" "}
                {progress?.directory}
                {bulkIndex && ` · 경과 ${Math.round((Date.now() - bulkIndex.started) / 1000)}초`}
              </span>
              <span className="index-privacy">
                최초 스캔은 폴더 크기에 따라 시간이 걸릴 수 있습니다.
              </span>
            </div>
          )}

          <div
            className={`workspace-split placement-${placement}${searchVisible ? "" : " search-hidden"}`}
            style={workspaceStyle}
          >
            <section className="search-panel" id="search-panel" aria-label="빠른 검색" inert={!searchVisible} onKeyDown={event=>{
              if(event.defaultPrevented||event.nativeEvent.isComposing||event.nativeEvent.keyCode===229||document.querySelector('dialog[open],[role="menu"]')||(event.target as HTMLElement).closest('input,textarea,select,[contenteditable=true]'))return;
              const modifier=event.ctrlKey||event.metaKey;
              if(event.key==="Enter"&&modifier&&searchSelection.length===1){event.preventDefault();reveal(searchSelection[0]);}
              else if(event.key==="F5"){event.preventDefault();if(event.shiftKey)runSearchTool("copyOtherPane");else setRevision(value=>value+1);}
              else if(event.key==="F7"){event.preventDefault();runSearchTool("moveOtherPane");}
              else if(modifier&&event.shiftKey&&event.key.toLowerCase()==="c"){event.preventDefault();runSearchTool("copyPath");}
              else if(modifier&&event.shiftKey&&event.key.toLowerCase()==="i"){event.preventDefault();runSearchTool("invertSelection");}
            }}>

              <div className="search-controls">
                <div className="search-input-row">
                <div className="search-input-wrap">
                  <Search size={19} />
                  <SearchTextInput
                    ref={searchInput}
                    preview={searchEditing.preview}
                    aria-label="파일 검색"
                    aria-describedby="search-hint"
                    placeholder={within ? `‘${withinName}’ 안에서 찾기` : withContent ? "파일 이름과 본문으로 검색" : "파일 이름으로 검색"}
                    value={query}
                    maxLength={512}
                    onCompositionStart={searchEditing.onCompositionStart}
                    onChange={searchEditing.onChange}
                    onCompositionEnd={searchEditing.onCompositionEnd}
                    onKeyDown={(e) => {
                      if (
                        composingSearch.current ||
                        e.nativeEvent.isComposing ||
                        e.nativeEvent.keyCode === 229
                      )
                        return;
                      if (e.key === "ArrowDown" && result.entries.length) {
                        // 검색어 입력 중 ↓로 결과 목록의 선택 항목(없으면 첫 항목)으로 들어간다.
                        e.preventDefault();
                        setSearchCursor({ token: performance.now(), id: selected?.id, focus: true });
                        return;
                      }
                      if (e.key === "Enter" && query.trim() && isDesktop) {
                        void quickAccess("query", { query }).catch((cause) =>
                          notify(String(cause), true),
                        );
                        return;
                      }
                      if (e.key === "Escape") {
                        setQuery("");
                        e.currentTarget.blur();
                      }
                      if (e.key === "Enter" && query.trim())
                        setRecent((previous) =>
                          [
                            query.trim(),
                            ...previous.filter((q) => q !== query.trim()),
                          ].slice(0, 5),
                        );
                    }}
                  />
                  {query ? (
                    <button
                      className="icon-button"
                      aria-label="검색어 지우기"
                      onClick={() => setQuery("")}
                    >
                      <X size={15} />
                    </button>
                  ) : (
                    <kbd>
                      {/Mac/.test(navigator.platform) ? <Command size={10} /> : "Ctrl+"} K
                    </kbd>
                  )}
                </div>
                <button
                  className="icon-button search-hide-button"
                  aria-label="검색 영역 숨기기"
                  title={`검색 영역 숨기기 · ${searchToggleKey}`}
                  onClick={hideSearch}
                >
                  <SearchCloseIcon size={17} />
                </button>
                </div>
                <div className="search-refinements">
                <div className="search-method">
                  <label>
                    검색 방식
                    <select
                      aria-label="검색 방식"
                      title={searchModeHelp[mode].summary}
                      value={mode}
                      onChange={(event) =>
                        setMode(event.target.value as SearchMode)
                      }
                    >
                      <option value="normal">일반 · 포함 / AND</option>
                      <option value="wildcard">와일드카드 · * ?</option>
                      <option value="regex">정규식</option>
                      <option value="fuzzy">퍼지 · 오타 허용</option>
                      <option value="initials">초성 + 일반 검색</option>
                    </select>
                  </label>
                  <label className="case-option">
                    <input
                      type="checkbox"
                      checked={caseSensitive}
                      disabled={mode === "initials"}
                      onChange={(event) =>
                        setCaseSensitive(event.target.checked)
                      }
                    />
                    대소문자
                  </label>
                  {isDesktop && (
                    <label className="case-option" title="파일 이름과 함께 한글·오피스·PDF 문서의 내용에서도 찾습니다">
                      <input
                        type="checkbox"
                        checked={searchContent}
                        onChange={(event) => setSearchContent(event.target.checked)}
                      />
                      본문
                    </label>
                  )}
                  <span className="search-mode-help">
                    <button type="button" aria-label="검색 방식 사용법" aria-describedby="search-mode-tooltip"
                      onClick={() => { setHelpSection(searchModeHelp[mode].section); setModal("help"); }}>
                      <CircleHelp size={14} />
                    </button>
                    <span role="tooltip" id="search-mode-tooltip">
                      <strong>{searchModeHelp[mode].title}</strong>
                      <span>{searchModeHelp[mode].summary}</span>
                      <ul>{searchModeHelp[mode].examples.map(([example, meaning]) => <li key={example}><code>{example}</code> {meaning}</li>)}</ul>
                      <small>눌러서 도움말의 자세한 설명 보기 · F1</small>
                    </span>
                  </span>
                </div>
                <div className="search-scope">
                  <label>
                    <HardDrive size={12} />
                    <select
                      aria-label="검색할 폴더"
                      value={within ? "@within" : scope}
                      onChange={(e) => {
                        const value = e.target.value;
                        if (value === "@here") return searchIn(activeLocation);
                        setWithin(undefined);
                        setUnindexed(undefined);
                        setScope(value);
                      }}
                    >
                      <option value="">모든 연결 폴더</option>
                      {within && <option value="@within">‘{withinName}’ 폴더 안</option>}
                      <option value="@here">지금 보는 폴더만</option>
                      <optgroup label="연결 폴더">
                        {roots.map((r) => (
                          <option key={r.id} value={r.id}>
                            {r.name}
                          </option>
                        ))}
                      </optgroup>
                    </select>
                    <ChevronDown size={11} />
                  </label>
                  <button
                    className={within ? "active" : ""}
                    aria-label="지금 보는 폴더에서만 찾기"
                    aria-pressed={!!within}
                    title={within ? `‘${withinName}’ 폴더와 그 아래에서만 찾는 중 · 누르면 해제` : "지금 보는 폴더와 그 아래에서만 찾기"}
                    onClick={() => within ? setWithin(undefined) : searchIn(activeLocation)}
                  >
                    <FolderSearch size={13} />
                  </button>
                  <button
                    title="검색 조건 저장"
                    aria-label="검색 조건 저장"
                    onClick={() => {
                      setPresetName(query);
                      setModal("saveSearch");
                    }}
                  >
                    <Star size={12} />
                  </button>
                  <button
                    title={`불러온 ${result.entries.length.toLocaleString()}개 결과를 CSV·TXT·TSV·HTML로 저장`}
                    aria-label="검색 결과 내보내기"
                    disabled={!result.entries.length}
                    onClick={() => void exportResults()}
                  >
                    <Download size={12} />
                  </button>
                  <button
                    title="설정에서 전체 경로 검색 변경"
                    onClick={() => setModal("settings")}
                  >
                    {fullPath ? "전체 경로 검색" : "파일명 검색"}
                    <Settings2 size={12} />
                  </button>
                </div>
                </div>
                <p className="visually-hidden" id="search-hint">
                  {mode === "wildcard"
                    ? "전체 파일명에 적용 · 예: *보고서*.pdf, IMG_????.jpg"
                    : mode === "regex"
                      ? "예: ^보고서.*\\.pdf$ · 전후방 탐색·역참조 제외"
                      : mode === "fuzzy"
                        ? "3~5자: 오타 1자 · 6자 이상: 2자 · 정확한 결과 우선"
                        : mode === "initials"
                          ? "ㅂㄱㅅ · 보고서 · Report 모두 검색 · 공백 AND · ext:pdf"
                          : isDesktop
                            ? "공백 AND · | OR · ! 제외 · ext:pdf · size:>10mb · dm:today"
                            : '공백은 AND · "업무 계획"은 구문 검색 · ext:pdf,docx'}
                </p>
                <div className="search-filters">
                  {filters.map((filter) => (
                    <button
                      key={filter.id}
                      className={category === filter.id ? "active" : ""}
                      onClick={() => setCategory(filter.id)}
                      aria-pressed={category === filter.id}
                    >
                      <filter.icon size={13} />
                      {filter.name}
                    </button>
                  ))}
                  <span className="period-filters" role="group" aria-label="수정한 때">
                    {searchPeriods.map((item) => (
                      <button
                        key={item.id}
                        className={period === item.id ? "active" : ""}
                        aria-pressed={period === item.id}
                        title={period === item.id ? "누르면 전체 기간으로 돌아갑니다" : item.title}
                        onClick={() => setPeriod(period === item.id ? "" : item.id)}
                      >
                        {item.name}
                      </button>
                    ))}
                  </span>
                </div>

              </div>
              {searchError && (
                <div className="search-error" role="alert">
                  {searchError}
                </div>
              )}
              {isDesktop && searchContent && (
                <ContentSearchNotice client={client} onCancel={() => setSearchContent(false)} onReading={setReadingContent} onReady={() => setRevision((value) => value + 1)} onError={(message) => notify(message, true)} />
              )}
              {unindexed && (
                <div className="search-corrected" role="group" aria-label="연결하지 않은 폴더">
                  <span>‘{unindexed.path.split("/").pop() || places.find((place) => place.id === unindexed.rootId)?.name}’ 폴더는 아직 색인하지 않아 하위 폴더까지 찾을 수 없습니다.</span>
                  <button disabled={scanning} onClick={() => void connectAndSearch(unindexed)}>연결하고 찾기</button>
                  <button onClick={() => setUnindexed(undefined)}>닫기</button>
                </div>
              )}
              {result.contentSource === "spotlight" && (
                <div className="search-corrected" role="status">
                  <span>본문 조건(content:)은 macOS Spotlight 결과입니다. 설정에서 ‘본문 검색’을 켜면 이 앱의 본문 색인으로 찾습니다.</span>
                </div>
              )}
              {result.corrected && (
                <div className="search-corrected" role="status">
                  <span>한/영 자판을 바꾼 <strong>‘{result.corrected}’</strong>(으)로 찾은 결과입니다.</span>
                  <button onClick={()=>setLiteralQuery(query)}>‘{query}’ 그대로 찾기</button>
                </div>
              )}
              {result.partial && (
                <div className="search-error" role="status">
                  시간 한도로 부분 결과를 표시합니다. 검색 폴더·확장자·검색어를
                  좁혀 주세요. 결과 수는 확인된 항목 기준입니다.
                </div>
              )}
              <div className="result-summary">
                <span title={`검색 엔진 ${result.elapsed.toFixed(2)}ms · 전체 ${Math.round(latency)}ms`}>
                  {!ready || !indexReady ? <span role="status"><LoaderCircle size={12} className="spin" /> 인덱스 불러오는 중…</span> : query || conditioned ? (
                    <>
                      검색 결과 <strong>{result.total.toLocaleString()}</strong>
                    </>
                  ) : (
                    <>
                      전체 항목 <strong>{count.toLocaleString()}</strong>
                    </>
                  )}
                  {searching && <LoaderCircle size={12} className="spin" />}
                </span>
                {searchSort ? (
                  <button className="result-order" title="열 정렬을 풀고 기본 순서로 봅니다" onClick={() => setSearchSort(undefined)}>{query ? "관련도순으로" : "최근 수정순으로"}</button>
                ) : (
                  <span className="result-order" title={query ? "이름이 같은 것 → 앞부분이 같은 것 → 들어 있는 것 → 초성 순이며, 같으면 최근에 수정한 것부터" : "최근에 수정한 것부터"}>{query ? "관련도순" : "최근 수정순"}</span>
                )}
                {result.total > result.entries.length && (
                  <><span className="result-hint">{result.entries.length.toLocaleString()}개 표시</span><button className="load-more-results" disabled={searching} onClick={()=>setSearchPage({key:searchKey,offset:result.entries.length})}>더 보기</button></>
                )}
                <SearchColumnPicker
                  columns={searchColumns}
                  onChange={setSearchColumns}
                />
              </div>
              <FileTable
                resetKey={JSON.stringify([
                  query,
                  mode,
                  caseSensitive,
                  category,
                  scope,
                  within,
                  period,
                  withContent,
                  fullPath,
                  searchSort,
                ])}
                snippets={result.snippets}
                // 다 읽기 전에는 ‘없습니다’라고 하지 않는다.
                empty={!indexReady ? <strong>인덱스를 불러오는 중입니다</strong> : readingContent || (!searching && (conditioned || (query && isDesktop && !searchContent))) ? <>
                  <strong>{readingContent ? "지금까지 읽은 문서에는 없습니다" : "검색 결과가 없습니다"}</strong>
                  {conditioned && <button className="button secondary small" onClick={clearConditions}>유형·폴더·기간 조건 지우기</button>}
                  {query && isDesktop && !searchContent && <button className="button secondary small" onClick={() => setSearchContent(true)}>문서 본문에서도 찾기</button>}
                </> : undefined}
                entries={result.entries}
                roots={roots}
                search
                columns={searchColumns}
                onColumnsChange={setSearchColumns}
                sortState={searchSort??null}
                onSortChange={setSearchSort}
                selected={selected?.id}
                selectedIds={searchSelection.map(entry=>entry.id)}
                onMultiSelect={entries=>{setSearchSelection(entries);if(!entries.length)setSelected(undefined);}}
                query={result.corrected??query}
                searchMode={mode}
                caseSensitive={caseSensitive}
                onSelect={selectResult}
                cursor={searchCursor}
                renaming={searchRenaming}
                onRename={async(entry,name)=>{
                  await client.request("operation",{action:"rename",entries:[{rootId:entry.rootId,path:entry.path}],name});
                  renamedResult.current={rootId:entry.rootId,path:entry.parent?`${entry.parent}/${name}`:name,at:performance.now()};
                  setRevision(value=>value+1);notify(`이름을 ‘${name}’(으)로 바꿨습니다.`);
                }}
                onRenameEnd={()=>setSearchRenaming(undefined)}
                onOpen={(entry) => void openResult(entry)}
                onQuickPreview={setPreview}
                compact={density === "compact"}
                onContextMenu={(entry,x,y,shift)=>{
                  const chosen = searchSelection.some((item) => item.id === entry.id) ? searchSelection : [entry];
                  if (chosen !== searchSelection) setSearchSelection(chosen);
                  if (shift && windowsShell && !demo) void openWindowsMenu(chosen, { x, y });
                  else setSearchContext({ entry, x, y });
                }}
              />
              <FileActions client={client} entries={searchSelection} location={{rootId:searchSelection[0]?.rootId??"",path:searchSelection[0]?.parent??""}}
                disabled={!ready||demo} active scope="search" selectionOnly clipboard={clipboard} onClipboard={setClipboard}
                onChanged={()=>setRevision(value=>value+1)} onMessage={notify} onPreview={setPreview} onSelectAll={()=>setSearchSelection(result.entries)}
                toolRequest={searchTool} onMore={(x,y)=>{if(searchSelection[0])setSearchContext({entry:searchSelection[0],x,y});}}
                onRename={!demo?entry=>{setSelected(entry);setSearchSelection([entry]);setSearchRenaming({id:entry.id,token:performance.now()});}:undefined}
                onFileTool={(action,entries)=>void runFileTool(action,entries)} />
              {searchSelection.length>0 && (
                <div className="search-selection">
                  <span title={searchSelection[0]?.name}>{searchSelection.length>1?`${searchSelection.length.toLocaleString()}개 선택`:searchSelection[0]?.name}</span>
                  <button
                    title="활성 탐색창의 새 탭에서 위치 열기"
                    onClick={() => {const entry=selected??searchSelection[0];if(entry)reveal(entry,true);}}
                  >
                    새 탭에서 열기
                    <ArrowUpRight size={12} />
                  </button>
                  {(selected??searchSelection[0])?.kind === "file" && (
                    <button onClick={() => setPreview(selected??searchSelection[0])}>
                      미리보기
                    </button>
                  )}
                  {isDesktop && (
                    <button title={`여러 폴더의 항목을 담아 한 번에 처리합니다 · ${isMac ? "⌘B" : "Ctrl+B"}`} onClick={() => void runFileTool("collect", searchSelection)}>
                      모음에 담기
                      <PackagePlus size={12} />
                    </button>
                  )}
                </div>
              )}
            </section>

            {searchVisible ? (
              <ResizeHandle
                value={ratio}
                vertical={vertical}
                reverse={reverse}
                onChange={setRatio}
                label="검색과 탐색 영역 크기 조절"
              />
            ) : (
              <button
                className="search-rail"
                aria-label="검색 영역 보이기"
                aria-controls="search-panel"
                aria-expanded={false}
                title={`검색 영역 보이기 · ${searchToggleKey}`}
                onClick={focusSearch}
              >
                <Search size={17} strokeWidth={2.2} />
                <span className="search-rail-label">검색 열기</span>
                {query.trim() && (
                  <span className="search-rail-badge" title={`‘${query.trim()}’ 검색 결과`}>
                    {result.total.toLocaleString()}
                  </span>
                )}
                <kbd>{searchToggleKey}</kbd>
              </button>
            )}

            <section className="explorers-section" aria-label="파일 탐색">

              <div
                className={`explorers arrangement-${arrangement} panes-${panes.length}`}
                style={paneStyle}
              >
                {panes.map((pane, i) => (
                  <div className="pane-slot" key={pane.id}>
                    {ready && (
                      <Explorer
                        pane={pane}
                        undo={history.undo ? { label: history.undo, run: () => void revertLast(true) } : undefined}
                        compact={density === "compact"}
                        otherPane={
                          panes.length > 1
                            ? (() => {
                                const other = panes[(i + 1) % panes.length];
                                const tab = other.tabs.find(
                                  (tab) => tab.id === other.activeTab,
                                )!;
                                const location = tab.history[tab.cursor];
                                return {
                                  location,
                                  label: `탐색창 ${((i + 1) % panes.length) + 1} · ${allRoots.find((root) => root.id === location.rootId)?.name ?? ""}/${location.path}`,
                                };
                              })()
                            : undefined
                        }
                        onNavigateOther={(location) => {
                          if (panes.length > 1)
                            navigate(
                              location,
                              panes[(i + 1) % panes.length].id,
                            );
                        }}
                        onRevealLocation={(location) =>
                          void revealLocation(location)
                        }
                        onSearchHere={searchIn}
                        toolRequest={
                          toolRequest?.paneId === pane.id
                            ? toolRequest
                            : undefined
                        }
                        clipboard={clipboard}
                        onClipboard={setClipboard}
                        onMessage={notify}
                        onChanged={() => setRevision((value) => value + 1)}
                        revealEntry={revealTargets[pane.id]}
                        roots={allRoots}
                        client={client}
                        active={activePane === pane.id}
                        revision={revision}
                        number={i + 1}
                        onActivate={() => setActivePane(pane.id)}
                        onChange={(updated) =>
                          setPanes((previous) =>
                            previous.map((p) =>
                              p.id === updated.id ? updated : p,
                            ),
                          )
                        }
                        onNavigate={(location, newTab) =>
                          navigate(location, pane.id, newTab)
                        }
                        onPreview={setPreview}
                        onOpenFile={(entry) => void openResult(entry)}
                        onFavorite={toggleFavorite}
                        onFileTool={(action, entries) => void runFileTool(action, entries)}
                        onWindowsMenu={windowsShell ? (locations, point) => void openWindowsMenu(locations, point) : undefined}
                        onError={(message) => notify(message, true)}
                        onRefresh={(rootId) => {
                          const root = roots.find((r) => r.id === rootId);
                          if (root) void indexRoot(root);
                        }}
                      />
                    )}
                  </div>
                ))}
                {panes.length === 2 && arrangement !== "grid" && (
                  <ResizeHandle
                    value={paneRatio}
                    vertical={arrangement === "column"}
                    min={20}
                    max={80}
                    onChange={setPaneRatio}
                    label="두 탐색창 크기 조절"
                  />
                )}
              </div>
            </section>
          </div>
        </main>
      </div>
      <JobBar onFinished={finishJob} />

      {modal === "commands" && (
        <CommandPalette
          commands={quickCommands}
          onClose={() => setModal(null)}
        />
      )}
      {folderPicker && (
        <FolderPicker
          client={client}
          onClose={() => setFolderPicker(false)}
          onSelect={(absolutePath) => {
            setFolderPicker(false);
            void indexRoot({
              id: "",
              name: absolutePath,
              absolutePath,
              count: 0,
              lastIndexed: 0,
              skipped: 0,
            });
          }}
        />
      )}
      {searchContext && (
        <FileContextMenu
          x={searchContext.x}
          y={searchContext.y}
          entries={searchSelection}
          pasteable={(isDesktop || !!clipboard)&&searchSelection.length===1&&searchSelection[0]?.kind==="directory"}
          pasteLabel="선택한 폴더에 붙여넣기"
          otherPane={panes.length > 1}
          hidden={preferences.showHidden}
          onClose={closeSearchContext}
          onAction={runSearchTool}
          onWindowsMenu={windowsShell && !demo ? () => void openWindowsMenu(searchSelection, searchContext) : undefined}
          searching
        />
      )}
      {searchTransfer&&<Modal title={searchTransfer.action==="copy"?"검색 결과를 다른 탐색창으로 복사":"검색 결과를 다른 탐색창으로 이동"} onClose={()=>{if(!searchTransferBusy)setSearchTransfer(undefined);}}>
        <div className="modal-content"><p>{searchSelection.length.toLocaleString()}개 항목을 전송할 탐색창을 선택하세요.</p>
          <select aria-label="검색 결과 전송 대상" value={searchTransfer.paneId} disabled={searchTransferBusy} onChange={event=>setSearchTransfer({...searchTransfer,paneId:event.target.value})}>
            {panes.map(pane=>{const tab=pane.tabs.find(tab=>tab.id===pane.activeTab)??pane.tabs[0],location=tab.history[tab.cursor];return <option key={pane.id} value={pane.id}>탐색창 {panes.indexOf(pane)+1} · {locationPath(allRoots.find(root=>root.id===location.rootId),location.path)}</option>;})}
          </select>
          <button className="button primary" disabled={searchTransferBusy||!searchSelection.length} onClick={async()=>{
            const pane=panes.find(pane=>pane.id===searchTransfer.paneId);if(!pane)return;
            const tab=pane.tabs.find(tab=>tab.id===pane.activeTab)??pane.tabs[0];setSearchTransferBusy(true);
            try{await client.request("operation",{action:searchTransfer.action,entries:searchSelection.map(({rootId,path})=>({rootId,path})),destination:tab.history[tab.cursor]});setRevision(value=>value+1);setSearchTransfer(undefined);notify("선택한 검색 결과를 전송했습니다.");}
            catch(cause){notify(String(cause),true);}finally{setSearchTransferBusy(false);}
          }}>{searchTransferBusy?"전송 중…":searchTransfer.action==="copy"?"복사":"이동"}</button>
        </div>
      </Modal>}
      {exclusionRoot&&<IndexExclusions root={exclusionRoot} places={places} onSave={indexRoot} onClose={()=>setExclusionRoot(undefined)}/>}
      {modal === "tools" && (
        <Modal
          title="도구"
          subtitle={`활성 탐색창 ${panes.findIndex((pane) => pane.id === activePane) + 1}의 현재 폴더와 선택 항목에 적용합니다.`}
          onClose={() => setModal(null)}
          wide
        >
          <div className="tools-tabs" role="tablist" aria-label="도구 종류" onKeyDown={e=>{if(["ArrowLeft","ArrowRight","Home","End"].includes(e.key)){e.preventDefault();const next=e.key==="Home"?"files":e.key==="End"?"clipboard":toolsTab==="files"?"clipboard":"files";setToolsTab(next);requestAnimationFrame(()=>document.querySelector<HTMLButtonElement>(`.tools-tabs [data-tab="${next}"]`)?.focus());}}}><button role="tab" data-tab="files" tabIndex={toolsTab==="files"?0:-1} aria-selected={toolsTab==="files"} onClick={()=>setToolsTab("files")}>파일 도구</button><button role="tab" data-tab="clipboard" tabIndex={toolsTab==="clipboard"?0:-1} aria-selected={toolsTab==="clipboard"} onClick={()=>setToolsTab("clipboard")}>클립보드</button></div>
          {toolsTab==="clipboard"?<ClipboardHistory/>:<><div className="toolbox-grid">
            {toolCards.map((tool) => (
              <button
                key={tool.action}
                className="toolbox-card"
                disabled={
                  ((tool.action === "compare" ||
                    tool.action === "copyOtherPane") &&
                    panes.length < 2) ||
                  (!isDesktop && desktopTools.includes(tool.action))
                }
                onClick={() => {
                  if (tool.action === "basket") return setModal("basket");
                  setModal(null);
                  runTool(tool.action);
                }}
              >
                <span className={`toolbox-icon tool-${tool.action}`}>
                  <tool.icon size={23} />
                </span>
                <strong>{tool.title}</strong>
                <p>{tool.detail}</p>
                <ArrowUpRight className="toolbox-arrow" size={16} />
              </button>
            ))}
          </div>
          <footer className="toolbox-footer">
            <Keyboard size={15} />
            <span>우클릭 메뉴에서도 도구를 실행할 수 있습니다.</span>
            <kbd>Esc</kbd>
          </footer></>}
        </Modal>
      )}
      {modal === "folders" && (
        <Modal
          title="인덱스 관리"
          subtitle="검색할 폴더를 연결하고 인덱스를 최신 상태로 유지하세요."
          onClose={() => setModal(null)}
        >
          <div className="modal-content">
            {onboarding && !roots.length && (
              <div className="onboarding-note" role="status">
                <strong>검색할 폴더를 먼저 설정해 주세요.</strong>
                <p>
                  자주 쓰는 폴더를 골라 바로 시작하거나, 아래의 폴더 연결 버튼으로
                  다른 폴더를 선택하세요.
                </p>
                {!suggested && <p role="status">추천 폴더를 확인하고 있습니다…</p>}
                {!!suggested?.length && (
                  <div className="suggested-roots" aria-label="추천 폴더">
                    {suggested.map((item) => (
                      <label key={item.path}>
                        <input
                          type="checkbox"
                          disabled={item.connected || !item.found}
                          checked={item.connected || suggestedPicked.includes(item.path)}
                          onChange={(event) =>
                            setSuggestedPicked((previous) =>
                              event.target.checked ? [...previous, item.path] : previous.filter((path) => path !== item.path),
                            )
                          }
                        />
                        <span>
                          <strong>{item.label}</strong>
                          <small title={item.path}>{item.path}</small>
                        </span>
                        <small>{item.company && "부서 지정 · "}{folderNote(item)}</small>
                      </label>
                    ))}
                    <button
                      className="button primary small"
                      disabled={scanning || !suggestedPicked.length}
                      onClick={() => void connectSuggested()}
                    >
                      선택한 폴더 연결 ({suggestedPicked.length}개)
                    </button>
                  </div>
                )}
              </div>
            )}
            <div className="info-note">
              <ShieldCheck size={16} />
              <span>
                파일명·경로·크기·수정일을 이 PC에 인덱싱합니다. 연결 폴더의
                변경을 자동으로 반영합니다. 문서 내용까지 찾으려면 검색 영역의 ‘본문’을 켜세요.
              </span>
            </div>
            {demo ? (
              <div className="folder-manager-empty">
                <Database size={32} />
                <h3>내 폴더를 연결해 시작하세요</h3>
                <p>현재 표시된 샘플은 실제 파일이 아닙니다.</p>
              </div>
            ) : (
              <div className="managed-roots">
                {roots.map((root) => (
                  <div className="managed-root" key={root.id}>
                    <span className={`managed-folder-icon volume-${root.volume || "local"}`}>
                      {root.volume === "network" ? <Network size={22} /> : root.volume === "webdav" ? <Globe size={22} /> : root.volume === "cloud" ? <Cloud size={22} /> : root.volume === "removable" ? <Usb size={22} /> : <Folder size={22} />}
                    </span>
                    <div>
                      <strong title={root.absolutePath}>{root.name} <span className="volume-badge">{volumeLabel(root.volume)}</span> <span className="refresh-badge">{root.refreshMinutes ? `${root.refreshMinutes}분마다 확인` : "실시간 감시"}</span></strong>
                      <p className="root-path">{root.absolutePath}</p>
                      {root.watchError && (
                        <p className="error-text">{root.watchError}</p>
                      )}
                      <p>
                        {root.count.toLocaleString()}개 항목 ·{" "}
                        {new Date(root.lastIndexed).toLocaleString("ko-KR")}
                        {root.skipped > 0 && (
                          <span className="error-text">
                            {" "}
                            · 제외 항목 {root.skipped}개
                          </span>
                        )}
                      </p>
                    </div>
                    <button className="button secondary small" disabled={scanning} aria-label={`${root.name} 인덱스 제외 폴더 설정`} onClick={()=>setExclusionRoot(root)}>제외 폴더{root.excludedPaths?.length?` ${root.excludedPaths.length}`:""}</button>
                    <button
                      className="icon-button"
                      disabled={scanning}
                      title="로컬 폴더 다시 인덱싱"
                      aria-label={`${root.name} 다시 인덱싱`}
                      onClick={() => void indexRoot(root)}
                    >
                      <RefreshCw size={16} />
                    </button>
                    <button
                      className="icon-button disconnect"
                      disabled={scanning}
                      title="원본은 유지하고 연결만 해제"
                      aria-label={`${root.name} 연결 해제`}
                      onClick={() => void disconnect(root.id)}
                    >
                      <X size={17} />
                    </button>
                  </div>
                ))}
              </div>
            )}
            <button
              className="button primary full-width"
              disabled={scanning || !ready}
              onClick={() => void connectFolder()}
            >
              {scanning ? (
                <LoaderCircle className="spin" size={16} />
              ) : (
                <FolderPlus size={16} />
              )}
              {scanning ? "폴더를 인덱싱하고 있습니다" : "검색할 폴더 연결"}
            </button>
            <form className="network-connect" onSubmit={event=>{event.preventDefault();void connectNetwork();}}>
              <label htmlFor="network-target"><strong>네트워크·웹 드라이브 연결</strong><span>{isMac?"smb://서버/공유, https://서버/WebDAV, afp://, nfs:// 주소나 /Volumes 경로":"\\\\서버\\공유\\폴더, Z:\\폴더, smb://서버/공유, https://서버/WebDAV 주소"}를 입력하면 운영체제 로그인 창으로 연결한 뒤 색인합니다. OneDrive·Google Drive·iCloud 같은 클라우드 폴더는 위 버튼으로 선택하세요.</span></label>
              <div><input id="network-target" aria-label="네트워크 위치 주소" placeholder={isMac?"smb://nas.local/공유":"\\\\nas\\공유\\업무"} value={networkTarget} disabled={networkBusy||scanning||!ready} onChange={event=>setNetworkTarget(event.target.value)}/><button className="button secondary" type="submit" disabled={networkBusy||scanning||!ready||!networkTarget.trim()}>{networkBusy?<LoaderCircle className="spin" size={15}/>:<Network size={15}/>}{networkBusy?"연결 중":"연결 후 색인"}</button></div>
            </form>
            <p className="modal-footnote">
              인덱스는 이 PC에 저장됩니다. 로컬·클라우드 폴더는 변경을 실시간으로 반영하고, 네트워크·WebDAV 드라이브는 다른 PC의 변경까지 반영하도록 주기적으로 다시 확인합니다. 연결 해제는 원본 파일에 영향을 주지 않습니다.
            </p>
          </div>
        </Modal>
      )}
      {modal === "settings" && (
        <Modal
          title="프로그램 설정"
          subtitle="사용자 설정은 이 PC에 저장되며 다시 실행해도 유지됩니다."
          className="settings-modal"
          onClose={() => settingsClose.current()}
        >
          <div className="modal-content settings-content">
            <AdvancedPreferences closeRequest={settingsClose} onClose={() => setModal(null)}>
            <label className="setting-row">
              <span>
                <strong>기본 검색 방식</strong>
                <p>
                  초성 + 일반 검색은 ㅂㄱㅅ, 보고서, 영문 파일명을 함께
                  지원합니다.
                </p>
              </span>
              <select
                aria-label="기본 검색 방식"
                value={defaultMode}
                onChange={(event) => {
                  const next = event.target.value as SearchMode;
                  if (isDesktop)
                    void desktopControl(
                      "searchMode",
                      undefined,
                      undefined,
                      next,
                    )
                      .then((status) => {
                        setDesktop(status);
                        setDefaultMode(next);
                        setMode(next);
                      })
                      .catch((cause) => notify(String(cause), true));
                  else {
                    setDefaultMode(next);
                    setMode(next);
                  }
                }}
              >
                <option value="initials">초성 + 일반 검색 (기본)</option>
                <option value="normal">일반 · 포함 / AND</option>
                <option value="wildcard">와일드카드</option>
                <option value="regex">정규식</option>
                <option value="fuzzy">퍼지 · 오타 허용</option>
              </select>
            </label>
            <div className="settings-section-title">
              <Monitor size={16} />
              화면과 작업 환경
            </div>
            <label className="setting-row">
              <span>
                <strong>화면 테마</strong>
                <p>눈에 편한 색상을 선택하세요.</p>
              </span>
              <select
                aria-label="화면 테마"
                value={theme}
                onChange={(event) =>
                  setTheme(event.target.value as typeof theme)
                }
              >
                <option value="light">라이트</option>
                <option value="dark">다크</option>
                <option value="system">시스템 설정</option>
              </select>
            </label>
            <label className="setting-row">
              <span>
                <strong>파일 목록 밀도</strong>
                <p>많은 파일을 한 화면에 표시할 수 있습니다.</p>
              </span>
              <select
                aria-label="파일 목록 밀도"
                value={density}
                onChange={(event) =>
                  setDensity(event.target.value as typeof density)
                }
              >
                <option value="comfortable">기본 · 43px</option>
                <option value="compact">촘촘하게 · 34px</option>
              </select>
            </label>
            {isDesktop && (
              <>
                <div className="settings-section-title">
                  <PanelBottomClose size={16} />
                  트레이·백그라운드
                </div>
                <label className="setting-row">
                  <span>
                    <strong>컴퓨터 로그인 시 자동 시작</strong>
                    <p>
                      {desktop?.autoStartError
                        ? `등록 오류: ${desktop.autoStartError}`
                        : "Windows·macOS에 로그인하면 트레이에서 시작합니다. 기본값은 켜짐입니다."}
                    </p>
                  </span>
                  <input
                    className="toggle"
                    type="checkbox"
                    aria-label="컴퓨터 로그인 시 자동 시작"
                    checked={desktop?.autoStart ?? true}
                    onChange={(event) =>
                      void desktopControl("autoStart", event.target.checked)
                        .then(setDesktop)
                        .catch((cause) => notify(String(cause), true))
                    }
                  />
                </label>
                <label className="setting-row">
                  <span>
                    <strong>프로그램을 트레이에서 시작</strong>
                    <p>
                      직접 실행할 때도 메인 창을 숨깁니다. 연결 폴더가 없으면
                      설정 화면을 표시합니다.
                    </p>
                  </span>
                  <input
                    className="toggle"
                    type="checkbox"
                    aria-label="프로그램을 트레이에서 시작"
                    checked={desktop?.startInTray ?? false}
                    onChange={(event) =>
                      void desktopControl("startInTray", event.target.checked)
                        .then(setDesktop)
                        .catch((cause) => notify(String(cause), true))
                    }
                  />
                </label>
                <label className="setting-row">
                  <span>
                    <strong>창을 닫아도 계속 실행</strong>
                    <p>
                      트레이에서 다시 열 수 있으며 파일 변경 감시를 유지합니다.
                    </p>
                  </span>
                  <input
                    className="toggle"
                    type="checkbox"
                    aria-label="창을 닫아도 계속 실행"
                    checked={desktop?.keepRunning ?? true}
                    onChange={(event) =>
                      void desktopControl("background", event.target.checked)
                        .then(setDesktop)
                        .catch((cause) => notify(String(cause), true))
                    }
                  />
                </label>
                <div className="setting-row">
                  <span>
                    <strong>전역 검색 단축키</strong>
                    <p>
                      {desktop?.shortcutError
                        ? `등록하지 못했습니다: ${desktop.shortcutError}`
                        : "다른 앱을 사용 중에도 빠른 검색창을 엽니다. 입력란에서 원하는 키 조합을 누른 뒤 적용하세요."}
                    </p>
                  </span>
                  <div className="shortcut-editor">
                    <input
                      aria-label="전역 검색 단축키"
                      placeholder={shortcutLabel(
                        desktop?.shortcut ?? "CommandOrControl+Shift+Space",
                        /Mac/.test(navigator.platform),
                      )}
                      value={shortcutDraft}
                      readOnly
                      onKeyDown={(event) => {
                        if (event.key === "Tab") return;
                        event.preventDefault();
                        if (
                          event.nativeEvent.isComposing ||
                          event.key === "Escape" ||
                          ["Control", "Shift", "Alt", "Meta"].includes(
                            event.key,
                          )
                        )
                          return;
                        if (!event.ctrlKey && !event.metaKey && !event.altKey) {
                          notify(
                            "Ctrl, Command, Alt 중 하나를 함께 눌러 주세요.",
                            true,
                          );
                          return;
                        }
                        const key =
                          event.code === "Space"
                            ? "Space"
                            : event.code.startsWith("Key")
                              ? event.code.slice(3)
                              : event.code.startsWith("Digit")
                                ? event.code.slice(5)
                                : event.code;
                        setShortcutDraft(
                          [
                            event.ctrlKey && "Control",
                            event.metaKey &&
                              (/Mac/.test(navigator.platform)
                                ? "Command"
                                : "Super"),
                            event.altKey && "Alt",
                            event.shiftKey && "Shift",
                            key,
                          ]
                            .filter(Boolean)
                            .join("+"),
                        );
                      }}
                    />
                    <button
                      disabled={!shortcutDraft || shortcutSaving}
                      onClick={() => {
                        setShortcutSaving(true);
                        void desktopControl(
                          "shortcut",
                          undefined,
                          shortcutDraft,
                        )
                          .then((status) => {
                            setDesktop(status);
                            setShortcutDraft("");
                            notify("검색 단축키를 변경했습니다.");
                          })
                          .catch((cause) => notify(String(cause), true))
                          .finally(() => setShortcutSaving(false));
                      }}
                    >
                      적용
                    </button>
                    <button
                      disabled={shortcutSaving}
                      onClick={() =>
                        setShortcutDraft("CommandOrControl+Shift+Space")
                      }
                    >
                      기본값
                    </button>
                  </div>
                </div>
                <div className="desktop-actions">
                  <button
                    className="button secondary"
                    onClick={() => void desktopControl("hide")}
                  >
                    <PanelBottomClose size={14} />
                    트레이로 숨기기
                  </button>
                  <button
                    className="button secondary"
                    onClick={() => void desktopControl("quit")}
                  >
                    완전히 종료
                  </button>
                </div>
              </>
            )}
            <label className="setting-row">
              <span>
                <strong>전체 경로에서 검색</strong>
                <p>파일명과 함께 상위 폴더 경로도 검색합니다.</p>
              </span>
              <input
                type="checkbox"
                className="toggle"
                checked={fullPath}
                onChange={(e) => setFullPath(e.target.checked)}
              />
            </label>
            <div className="setting-row">
              <span>
                <strong>검색 인덱스</strong>
                <p>
                  {demo ? "샘플 공간" : `${roots.length}개 폴더`} ·{" "}
                  {count.toLocaleString()}개 항목
                </p>
              </span>
              <button
                className="button secondary small"
                onClick={() => setModal("folders")}
              >
                폴더 관리
                <ArrowUpRight size={12} />
              </button>
            </div>
            <label className="setting-row"><span><strong>파일 종류별 색상</strong><p>문서·이미지·코드·미디어·압축 파일을 색으로 구분합니다.</p></span><input type="checkbox" className="toggle" checked={fileColors} onChange={event=>setFileColors(event.target.checked)} /></label>
            {isDesktop && <SettingsTransfer current={currentSettings} collect={() => collectSettings(currentSettings, roots.filter((root) => !root.demo), places, savedSearches, favorites)} defaultsFile={desktop?.defaultsFile} onImport={(file) => void importSettings(file)} notify={notify} />}
            <AboutPanel />
            <div className="info-note">
              <Zap size={16} />
              <span>
                검색 목표는 인덱싱 완료 후 1초 이내입니다. 하단에서 검색 엔진
                시간과 전체 응답 시간을 확인할 수 있습니다.
              </span>
            </div>
            <div className="info-note">
              <HardDrive size={16} />
              <span>
                연결 폴더와 인덱스, 화면 배치는 이 컴퓨터에 저장됩니다. 파일
                변경 후 자동으로 인덱스를 갱신합니다.
              </span>
            </div>
            </AdvancedPreferences>
          </div>
        </Modal>
      )}
      {(modal === "saveSearch" || modal === "saveWorkspace") && (
        <Modal
          title={modal === "saveSearch" ? "검색 조건 저장" : "작업 공간 저장"}
          subtitle={
            modal === "saveSearch"
              ? "검색어·검색 방식·필터를 함께 저장합니다"
              : "현재 창 개수·탭·폴더·배치를 함께 저장합니다"
          }
          onClose={() => setModal(null)}
        >
          <form
            onSubmit={(event) => {
              event.preventDefault();
              savePreset();
            }}
          >
            <div className="modal-content">
              <label className="field-label">
                이름
                <input
                  data-autofocus
                  aria-label="저장할 이름"
                  maxLength={80}
                  value={presetName}
                  onChange={(event) => setPresetName(event.target.value)}
                />
              </label>
            </div>
            <footer className="modal-footer">
              <button
                type="button"
                className="button secondary"
                onClick={() => setModal(null)}
              >
                취소
              </button>
              <button
                type="submit"
                className="button primary"
                disabled={!presetName.trim()}
              >
                저장
              </button>
            </footer>
          </form>
        </Modal>
      )}
      {modal === "basket" && (
        <Basket
          client={client}
          items={basket}
          roots={allRoots}
          target={(() => {
            const root = allRoots.find((item) => item.id === activeLocation.rootId);
            return root && !root.demo ? { location: activeLocation, label: locationLabel(root, activeLocation.path) } : undefined;
          })()}
          onItems={setBasket}
          onChanged={() => setRevision((value) => value + 1)}
          onMessage={notify}
          onReveal={reveal}
          onPreview={setPreview}
          onClose={() => setModal(null)}
        />
      )}
      {versionsOf && (
        <Versions
          client={client}
          entry={versionsOf}
          roots={allRoots}
          onOpen={(entry) => void openResult(entry)}
          onPreview={setPreview}
          onReveal={reveal}
          onClose={() => setVersionsOf(undefined)}
        />
      )}
      {appChoice && (
        <OpenWith
          {...appChoice}
          onChoose={(app) => { setAppChoice(undefined); void openWithApp(appChoice.entry, app.path); }}
          onClose={() => setAppChoice(undefined)}
        />
      )}
      {modal === "help" && <HelpCenter section={helpSection} onClose={() => { setModal(null); setHelpSection(undefined); }} />}
      {preview && allRoots.find((r) => r.id === preview.rootId) && (
        <Preview
          entry={preview}
          root={allRoots.find((r) => r.id === preview.rootId)!}
          onOpen={(entry) => void openResult(entry)}
          onClose={() => setPreview(undefined)}
        />
      )}
      {conflicts && <ConflictDialog items={conflicts.items} moving={conflicts.moving} onAnswer={conflicts.answer} />}
      {toast && (
        <div
          ref={toastBox}
          popover="manual"
          className={`toast ${toast.error ? "error" : ""}`}
          role={toast.error ? "alert" : "status"}
        >
          {toast.error ? <CircleHelp size={17} /> : <CheckCheck size={17} />}
          <span>{toast.message}</span>
          {(toast.undo || toast.redo) && (
            <button className="toast-action" title={`${toast.undo ? "실행 취소" : "다시 실행"}: ${toast.undo ?? toast.redo}`} onClick={() => void revertLast(!!toast.undo, toast.undoId)}>
              {toast.undo ? <Undo2 size={13} /> : <Redo2 size={13} />}
              {toast.undo ? "실행 취소" : "다시 실행"}
            </button>
          )}
          {toast.action && (
            <button className="toast-action" onClick={() => { setToast(undefined); toast.action!.run(); }}>{toast.action.label}</button>
          )}
          <button
            className="icon-button"
            aria-label="알림 닫기"
            onClick={() => setToast(undefined)}
          >
            <X size={14} />
          </button>
        </div>
      )}
    </div>
  );
}
