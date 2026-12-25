// 다른 PC로 옮기는 설정 파일: 담을 내용을 모으고, 가져오면 무엇이 바뀌는지 알려 주고, 고른 것만 남긴다.
import { invoke } from "@tauri-apps/api/core";
import { desktopControl } from "./client";
import { localDay } from "./clipTime";
import { explorerViews } from "./explorerView";
import { addressLocation, locationPath } from "./paths";
import { defaultPreferences, normalizePreferences, preferenceLabels, preferenceUnits, updatePreferences, type UserAction } from "./preferences";
import { defaultSearchColumns } from "./searchColumns";
import type { ConnectedRoot, Location, SavedSearch } from "./types";

// 설정은 저장하는 곳에 따라 셋으로 나눈다: 사용자 설정, 창·단축키, 화면 구성
type Group = "preferences" | "desktop" | "screen";
export type Settings = Record<Group, Record<string, unknown>>;

// PC마다 다른 폴더 번호 대신 폴더 경로로 적은 저장한 검색
export type SharedSearch = Omit<SavedSearch, "id" | "scope" | "within">;

export interface SettingsFile extends Settings {
  app: "every-directory";
  format: 1;
  folders: string[];
  savedSearches: SharedSearch[];
  favorites: string[];
}

// 연결할 폴더를 지금 열 수 있는지와 항목 수 어림
export interface FolderState { label: string; path: string; found: boolean; connected: boolean; estimate: number | null }
export interface SettingItem { id: string; label: string; detail: string; disabled?: boolean }
export interface SettingSection { title: string; items: SettingItem[] }

export const defaultToolbarItems = ["newTab", "newFolder", "refresh", "undo", "clipboard", "uuencode", "uudecode"];
export const defaultSettings: Settings = {
  preferences: { ...defaultPreferences },
  desktop: { keepRunning: true, shortcut: "CommandOrControl+Shift+Space", autoStart: true, startInTray: false, defaultSearchMode: "initials" },
  screen: {
    theme: "light", density: "comfortable", fileColors: false, toolbarItems: defaultToolbarItems, searchVisible: true, placement: "left", ratio: 43,
    arrangement: "column", paneRatio: 50, sidebarCollapsed: false, searchColumns: defaultSearchColumns, searchSort: null, fullPath: false, caseSensitive: false,
  },
};

const labels: Record<string, string> = {
  ...preferenceLabels,
  keepRunning: "창을 닫아도 계속 실행", shortcut: "전역 검색 단축키", autoStart: "컴퓨터 로그인 시 자동 시작", startInTray: "프로그램을 트레이에서 시작", defaultSearchMode: "기본 검색 방식",
  theme: "화면 테마", density: "파일 목록 밀도", fileColors: "파일 종류별 색상", toolbarItems: "상단 편의 아이콘", searchVisible: "검색 영역 표시", placement: "검색 영역 위치", ratio: "검색 영역 크기",
  arrangement: "탐색창 배치", paneRatio: "탐색창 크기", sidebarCollapsed: "사이드바 접기", searchColumns: "검색 결과의 열", searchSort: "검색 결과 정렬", fullPath: "전체 경로에서 검색", caseSensitive: "대소문자 구분",
};
const words: Record<string, string> = {
  light: "라이트", dark: "다크", system: "시스템 설정", comfortable: "기본", compact: "촘촘하게", left: "왼쪽", right: "오른쪽", top: "위", bottom: "아래", column: "세로", row: "가로", grid: "격자",
  blue: "파랑", violet: "보라", orange: "주황", green: "초록", initials: "초성 + 일반", normal: "일반", wildcard: "와일드카드", regex: "정규식", fuzzy: "퍼지",
};

// 설정값을 사람이 읽는 말로 바꾼다. 목록처럼 한마디로 쓸 수 없는 값은 빈 글이다.
function shown(key: string, value: unknown): string {
  if (typeof value === "boolean") return value ? "켬" : "끔";
  if (typeof value === "number") return `${Math.round(value)}${key.endsWith("atio") ? "%" : preferenceUnits[key as keyof typeof preferenceUnits] ?? ""}`;
  if (key === "defaultExplorerView") return explorerViews.find((view) => view.id === value)?.label ?? "";
  return typeof value === "string" ? words[value] ?? (value || "없음") : "";
}

// 바뀌는 점을 ‘전 → 후’로 적는다. 사용자 동작은 어떤 프로그램을 실행하는지 그대로 보여 준다.
function change(key: string, before: unknown, after: unknown): string {
  if (key === "userActions") return (after as UserAction[]).map((action) => `${action.name}: ${[action.program, ...action.args].join(" ")}`).join(" / ") || "모두 지움";
  const [old, next] = [shown(key, before), shown(key, after)];
  return next ? `${old} → ${next}` : "바뀜";
}

const same = (a: unknown, b: unknown) => JSON.stringify(a) === JSON.stringify(b);
const filterValues = (values: Record<string, unknown>, keep: (key: string, value: unknown) => boolean) => Object.fromEntries(Object.entries(values).filter(([key, value]) => keep(key, value)));

// 묶음마다 이 PC에서 아는 설정만 남기고, base와 같은 값은 뺀다.
function changed(settings: Settings, base: Settings): Settings {
  const group = (name: Group) => filterValues(settings[name], (key, value) => key in defaultSettings[name] && value !== undefined && !same(value, base[name][key]));
  return { preferences: group("preferences"), desktop: group("desktop"), screen: group("screen") };
}

// 지금 쓰는 내용을 모은다. 설정은 기본값에서 바꾼 것만 담아, 받는 PC에서 관계없는 설정을 건드리지 않는다.
export function collectSettings(current: Settings, roots: ConnectedRoot[], places: ConnectedRoot[], savedSearches: SavedSearch[], favorites: Location[]): SettingsFile {
  const address = ({ rootId, path }: Location) => {
    const root = [...roots, ...places].find((item) => item.id === rootId);
    return root && locationPath(root, path);
  };
  return {
    app: "every-directory",
    format: 1,
    folders: roots.map((root) => locationPath(root)),
    ...changed(current, defaultSettings),
    savedSearches: savedSearches.map(({ id: _id, scope, within, ...search }) => ({ ...search, folder: (within || scope ? address(within ?? { rootId: scope, path: "" }) : undefined) ?? search.folder })),
    favorites: favorites.flatMap((favorite) => address(favorite) ?? []),
  };
}

// 읽은 파일에서 쓸 수 있는 내용만 남긴다. 사람이 고친 파일도 있으므로 형식이 다른 값은 버린다.
export function cleanSettings(raw: Record<string, unknown>, current: Settings): SettingsFile {
  const texts = (value: unknown) => (Array.isArray(value) ? [...new Set(value.filter((item): item is string => typeof item === "string" && !!item))] : []);
  const values = (name: Group) => filterValues((raw[name] ?? {}) as Record<string, unknown>, (key, value) => {
    const usual = defaultSettings[name][key];
    return usual === null ? typeof value === "object" : typeof value === typeof usual;
  });
  const preferences = values("preferences");
  const searches = (Array.isArray(raw.savedSearches) ? raw.savedSearches : []) as SharedSearch[];
  return {
    app: "every-directory",
    format: 1,
    folders: texts(raw.folders),
    favorites: texts(raw.favorites),
    // 범위를 벗어난 숫자는 실제로 저장될 값으로 바꾼다.
    preferences: filterValues({ ...normalizePreferences({ ...current.preferences, ...preferences }) }, (key) => key in preferences),
    desktop: values("desktop"),
    screen: values("screen"),
    savedSearches: searches.filter((search) => typeof search?.name === "string" && typeof search.query === "string").map((search) => ({
      ...search,
      mode: ["normal", "initials", "wildcard", "regex", "fuzzy"].includes(search.mode) ? search.mode : "initials",
      category: typeof search.category === "string" ? search.category : "all",
      fullPath: search.fullPath === true,
      caseSensitive: search.caseSensitive === true,
      folder: typeof search.folder === "string" ? search.folder : undefined,
    })),
  };
}

// 폴더를 지금 연결할 수 있는지와 걸릴 시간을 알려 준다.
export function folderNote({ found, connected, estimate }: FolderState): string {
  if (connected) return "연결됨";
  if (!found) return "지금 열 수 없음";
  if (estimate === null) return "연결할 수 있음";
  if (estimate >= 50000) return "항목이 많아 수 분 걸릴 수 있음";
  return `상위 항목 약 ${estimate.toLocaleString()}개 · ${estimate > 20000 ? "1분 안팎" : "수 초"}`;
}

const folderName = (path: string) => path.split(/[\\/]/).filter(Boolean).pop() ?? path;

// 파일의 내용을 묶음별로 설명한다. 지금(base)과 같은 설정은 바꿀 것이 없으므로 뺀다.
export function describeSettings(file: SettingsFile, base: Settings, folders?: FolderState[]): SettingSection[] {
  const different = changed(file, base);
  const settings = (name: Group) => Object.entries(different[name]).map(([key, value]) => ({ id: `${name}/${key}`, label: labels[key] ?? key, detail: change(key, base[name][key], value) }));
  return [
    {
      title: "연결할 폴더",
      items: file.folders.map((path) => {
        const state = folders?.find((folder) => folder.path === path);
        return { id: `folders/${path}`, label: folderName(path), detail: state ? `${path} · ${folderNote(state)}` : path, disabled: state && (state.connected || !state.found) };
      }),
    },
    { title: "프로그램 설정", items: [...settings("preferences"), ...settings("desktop")] },
    { title: "화면 구성", items: settings("screen") },
    { title: "저장한 검색", items: file.savedSearches.map((search) => ({ id: `savedSearches/${search.name}`, label: search.name, detail: [search.query || "검색어 없음", search.folder && `${folderName(search.folder)} 폴더`].filter(Boolean).join(" · ") })) },
    { title: "즐겨찾기", items: file.favorites.map((path) => ({ id: `favorites/${path}`, label: folderName(path), detail: path })) },
  ].filter((section) => section.items.length);
}

// 고른 항목만 남긴다.
export function pickSettings(file: SettingsFile, picked: Set<string>): SettingsFile {
  const group = (name: Group) => filterValues(file[name], (key) => picked.has(`${name}/${key}`));
  return {
    ...file,
    folders: file.folders.filter((path) => picked.has(`folders/${path}`)),
    preferences: group("preferences"),
    desktop: group("desktop"),
    screen: group("screen"),
    savedSearches: file.savedSearches.filter((search) => picked.has(`savedSearches/${search.name}`)),
    favorites: file.favorites.filter((path) => picked.has(`favorites/${path}`)),
  };
}

// 가져온 검색을 저장한 검색에 더한다. 이름이 같으면 바꾼다.
export function mergeSearches(saved: SavedSearch[], added: SharedSearch[]): SavedSearch[] {
  const rest = saved.filter((search) => !added.some((next) => next.name === search.name));
  return [...rest, ...added.map((search) => ({ ...search, id: crypto.randomUUID(), scope: "" }))].slice(-30);
}

// 폴더 경로가 연결된 폴더(또는 이 PC의 드라이브) 안에 있으면 그 위치를 돌려준다.
export function findLocation(path: string, roots: ConnectedRoot[]): Location | undefined {
  try {
    return addressLocation(path, roots, "");
  } catch {
    return undefined;
  }
}

// 설정 파일의 내용이나, 내용이 없으면 부서 기본 설정을 읽는다. 부서 기본 설정이 없으면 undefined다.
export async function readSettings(current: Settings, content?: string): Promise<{ file: SettingsFile; folders: FolderState[] } | undefined> {
  const read = await invoke<{ settings: Record<string, unknown>; folders: FolderState[] } | null>("ed_request", { kind: "settingsRead", payload: { content } });
  return read ? { file: cleanSettings(read.settings, current), folders: read.folders } : undefined;
}

// 고른 내용을 사용자가 정한 파일에 저장한다. 취소하면 false다.
export async function saveSettings(file: SettingsFile): Promise<boolean> {
  const { save } = await import("@tauri-apps/plugin-dialog");
  const destination = await save({ title: "설정 내보내기", defaultPath: `Every Directory 설정_${localDay()}.json`, filters: [{ name: "설정 파일", extensions: ["json"] }] });
  if (!destination) return false;
  const content = await invoke<string>("ed_request", { kind: "settingsText", payload: file });
  await invoke("ed_request", { kind: "saveExport", payload: { destination, content } });
  return true;
}

// 사용자 설정과 창·단축키 설정을 저장한다. 회사 정책 등으로 바꾸지 못한 설정은 이유를 모아 돌려준다.
export async function applyStored({ preferences, desktop }: Pick<Settings, "preferences" | "desktop">, current: Settings): Promise<string[]> {
  const failed: string[] = [];
  const attempt = async (key: string, work: () => Promise<unknown>) => {
    try { await work(); } catch (cause) { failed.push(`${labels[key] ?? "프로그램 설정"}: ${cause instanceof Error ? cause.message : String(cause)}`); }
  };
  if (Object.keys(preferences).length) await attempt("", () => updatePreferences(normalizePreferences({ ...current.preferences, ...preferences })));
  const actions: Record<string, (value: never) => Promise<unknown>> = {
    keepRunning: (value) => desktopControl("background", value),
    autoStart: (value) => desktopControl("autoStart", value),
    startInTray: (value) => desktopControl("startInTray", value),
    shortcut: (value) => desktopControl("shortcut", undefined, value),
    defaultSearchMode: (value) => desktopControl("searchMode", undefined, undefined, value),
  };
  for (const [key, value] of Object.entries(desktop)) if (value !== undefined && actions[key]) await attempt(key, () => actions[key](value as never));
  return failed;
}
