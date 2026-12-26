import {loadPreferences} from "./preferences";
import type {
  ConnectedRoot,
  IndexProgress,
  Location,
  SearchOptions,
  SearchResult,
  QuickAccess,
  FileClipboard,
  FileOperation,
  ConflictChoice,
  ConflictItem,
  ConflictRequest,
  OperationResult,
  DocumentContent,
  FileEntry,
} from "./types";
import { convertFileSrc, invoke, isTauri } from "@tauri-apps/api/core";

export const isDesktop = isTauri();
export const isMac = /Mac|iPhone|iPad/.test(navigator.platform);
export const isWindows = /Win/i.test(navigator.platform);
export const supportsOCR = !isDesktop;
// Windows 셸이 만드는 메뉴(새로 만들기·탐색기 메뉴)를 쓸 수 있는지
export const windowsShell = isDesktop && isWindows;
export interface NativeNewResult {invoked:boolean;created:Location[];undo?:string|null;undoId?:number|null}

// 이름이 겹칠 때 고르기를 취소하면 파일 작업이 이 문구로 끝난다. 화면은 오류가 아니라 안내로 보여 준다.
export const cancelledMessage = "작업을 취소했습니다. 바뀐 파일은 없습니다.";
// 도중에 멈췄지만 먼저 끝난 항목이 있으면 엔진의 오류가 이 말로 끝난다.
export const partlyDoneMessage = "실행 취소로 되돌릴 수 있습니다";
// 되돌리지 못한 작업을 목록에서 뺄 수 있으면 엔진의 오류가 이 말로 끝난다.
export const skippableMessage = "건너뛸 수 있습니다";
type ConflictResolver = (items: ConflictItem[], moving: boolean) => Promise<Record<string, ConflictChoice> | undefined>;
let resolveConflicts: ConflictResolver | undefined;
let operationDone: ((result: OperationResult) => void) | undefined;

// 이름이 겹칠 때 물어볼 화면과, 파일이 바뀐 작업이 끝났을 때 알릴 화면을 등록한다.
// 등록하지 않은 창(빠른 검색)에서는 겹치는 이름에 번호를 붙인다.
export function watchOperations(resolver: ConflictResolver, done: (result: OperationResult) => void): () => void {
  resolveConflicts = resolver;
  operationDone = done;
  return () => { resolveConflicts = undefined; operationDone = undefined; };
}

// 지금 도는 파일 작업들이 시작한 때
const operations = new Set<{ at: number }>();
// 막 시작한 파일 작업이 있는지. 이때 읽은 목록은 반만 바뀌어 있다.
export const operationJustStarted = () => [...operations].some(({ at }) => performance.now() - at < 3000);

// 파일 작업을 보내고 되돌릴 수 있으면 화면에 알린다. 복사·이동은 이름이 겹치면 고른 방법으로 다시 보낸다.
async function runOperation<T extends OperationResult>(send: (conflict?: ConflictRequest) => Promise<T>, moving?: boolean): Promise<T> {
  let each: Record<string, ConflictChoice> = {};
  for (;;) {
    const started = { at: performance.now() };
    operations.add(started);
    const result = await send(moving === undefined || !resolveConflicts ? undefined : { all: "ask", each }).finally(() => operations.delete(started));
    if (!result?.conflicts || !resolveConflicts) {
      if (result?.undo || result?.lost) operationDone?.(result);
      return result;
    }
    const chosen = await resolveConflicts(result.conflicts, moving!);
    if (!chosen) throw new Error(cancelledMessage);
    each = { ...each, ...chosen };
  }
}
// 화면 좌표를 Windows가 쓰는 실제 화소로 바꾼다.
const screenPoint = (point?: { x: number; y: number }) => {
  const ratio = window.devicePixelRatio || 1;
  return point ? { x: Math.round(point.x * ratio), y: Math.round(point.y * ratio) } : null;
};
export async function windowsNewMenu(location:Location,point?:{x:number;y:number}):Promise<NativeNewResult>{
  const result = await invoke<NativeNewResult>("shell_new_menu",{location,point:screenPoint(point)});
  if (result.undo) operationDone?.({ undo: result.undo, undoId: result.undoId ?? undefined });
  return result;
}
// 고른 항목의 Windows 탐색기 메뉴를 연다. 명령을 실행했으면 true, 그냥 닫았으면 false다.
export async function windowsFileMenu(locations: Location[], point: { x: number; y: number }): Promise<boolean> {
  return invoke<boolean>("shell_file_menu", { locations: locations.map(({ rootId, path }) => ({ rootId, path })), point: screenPoint(point) });
}

export async function openExternalLink(url: string): Promise<void> {
  if (isDesktop)
    await invoke("ed_request", { kind: "openExternalLink", payload: { url } });
  else window.open(url, "_blank", "noopener,noreferrer");
}

export interface DesktopStatus {
  keepRunning: boolean;
  shortcutError?: string;
  tray: boolean;
  visible: boolean;
  shortcut: string;
  autoStart: boolean;
  autoStartEnabled: boolean;
  autoStartError?: string;
  startInTray: boolean;
  defaultSearchMode: import("./types").SearchMode;
  // 부서 기본 설정 파일이 있으면 그 경로
  defaultsFile?: string | null;
}

// 트레이 상태와 백그라운드 실행 설정을 네이티브 창 제어에 연결한다.
export async function desktopControl(
  action = "status",
  value?: boolean,
  shortcut?: string,
  mode?: string,
): Promise<DesktopStatus> {
  return invoke<DesktopStatus>("desktop_control", {
    action,
    value,
    shortcut,
    mode,
  });
}

// 빠른 검색창은 메인 화면과 독립적으로 표시하고 숨긴다.
export async function quickControl(
  action: string,
  location?: Location,
): Promise<void> {
  await invoke("quick_control", { action, location });
}

// 고른 앱(macOS)이나 운영체제 ‘연결 프로그램’ 창(Windows)으로 파일을 연다.
export async function openWith(location: Location, app?: string): Promise<void> {
  await invoke("open_with", { location, app: app ?? null });
}

// 선택 항목을 ZIP으로 묶어 파일 클립보드에 올리고 만든 파일 이름을 돌려준다.
export async function zipToClipboard(locations: Location[]): Promise<string> {
  return invoke<string>("zip_to_clipboard", { locations });
}

// 설정에 등록한 사용자 동작을 실행한다. 처음이면 실행할 명령을 돌려주고 확인을 기다린다.
export async function userAction(
  index: number,
  location: Location,
  confirm = false,
): Promise<{ confirm?: boolean; program?: string; args?: string[]; ran?: boolean }> {
  return invoke("user_action", { index, location, confirm });
}

// GitHub 최신 릴리스와 현재 버전을 비교한 결과
export interface UpdateInfo { current: string; latest: string | null; newer: boolean; url?: string; published?: string; notes?: string; message?: string }
export async function checkUpdate(): Promise<UpdateInfo> {
  return invoke<UpdateInfo>("ed_request", { kind: "checkUpdate", payload: {} });
}

// 최신 요청을 우선하는 네이티브 검색을 실행한다.
export async function quickSearch(
  options: SearchOptions,
): Promise<SearchResult> {
  return invoke<SearchResult>("quick_search", { options });
}

// 경로 문자열 대신 운영체제의 실제 파일 항목을 복사한다.
export async function copyFiles(
  locations: Location[],
  cut = false,
): Promise<void> {
  await invoke("copy_files", { locations, cut });
}

// 백그라운드 uuencode·uudecode 작업의 진행 상황(ed-job 이벤트).
export interface CodecJob { id: number; kind: "uuencode" | "uudecode"; name: string; done: number; total: number; state: "running" | "done" | "error" | "cancelled"; message?: string; output?: string; undo?: string | null; undoId?: number | null }

// uuencode·uudecode를 백그라운드에서 시작한다. 결과 파일은 원본과 같은 폴더에 name으로 만든다.
export function startCodec(action: "uuencode" | "uudecode", source: Location, name: string): Promise<number> {
  return invoke<number>("codec_job", { action, source, name });
}

// 실행 중인 인코딩·디코딩 작업을 취소한다.
export function cancelCodec(id: number): Promise<void> {
  return invoke("codec_cancel", { id });
}

// Finder·탐색기와 앱이 공유하는 파일 클립보드를 현재 폴더에 붙여넣는다.
export async function pasteFiles(
  destination: Location,
  clipboard?: FileClipboard,
): Promise<OperationResult & { cut: boolean }> {
  return runOperation((conflict) => invoke<OperationResult & { cut: boolean }>("paste_files", { destination, clipboard, conflict }), !!clipboard?.cut);
}

// 네트워크·웹 드라이브 주소(smb://, https:// WebDAV, \\서버\공유)를 운영체제에 연결하고 색인할 경로를 받는다.
export async function connectLocation(target: string): Promise<string> {
  if (!isDesktop) return target.trim();
  return invoke<string>("connect_location", { target });
}

// 다른 프로그램에서 끌어온 파일을 폴더에 복사한다.
export async function importDroppedFiles(paths: string[], destination: Location): Promise<void> {
  await runOperation((conflict) => invoke<OperationResult>("import_files", { paths, destination, conflict }), false);
}

// 모든 창이 공유하는 즐겨찾기와 최근 기록을 변경한다.
export async function quickAccess(
  action = "snapshot",
  payload: object = {},
): Promise<QuickAccess> {
  return invoke<QuickAccess>("ed_request", {
    kind: "quickAccess",
    payload: { ...payload, action },
  });
}

// 운영체제 클립보드에 텍스트를 복사한다.
export async function writeClipboard(text: string): Promise<void> {
  if (isDesktop) {
    const { writeText } = await import("@tauri-apps/plugin-clipboard-manager");
    await writeText(text);
  } else await navigator.clipboard.writeText(text);
}

// 사용자가 지정한 위치에 파일 사본을 저장한다.
export async function saveFileCopy(
  rootId: string,
  path: string,
  name: string,
): Promise<void> {
  const { save } = await import("@tauri-apps/plugin-dialog");
  const destination = await save({
    defaultPath: name,
    title: "파일 사본 저장",
  });
  if (destination)
    await invoke("ed_request", {
      kind: "saveCopy",
      payload: { location: { rootId, path }, destination },
    });
}

export interface ServerStatus {
  // 저장된 색인을 다 읽었는지. 웹 서버는 보내지 않는다.
  ready?: boolean;
  instanceId: string;
  roots: ConnectedRoot[];
  version: number;
  scanning: boolean;
  progress?: IndexProgress;
  // 지금 되돌리거나 다시 실행할 수 있는 작업 이름. 웹 서버는 보내지 않는다.
  undo?: string | null;
  redo?: string | null;
  // 시작할 때 색인을 읽지 못한 이유와, 연결 폴더 목록이나 즐겨찾기가 손상되어 처음 상태로 시작했다는 안내
  startupError?: string | null;
  startupNotice?: string | null;
}

// Tauri 엔진 또는 기존 웹 서버의 검색과 진행 상태를 화면에 연결한다.
export class IndexClient {
  onProgress?: (progress: IndexProgress) => void;
  onUpdate?: (status: ServerStatus) => void;
  onError?: (error: Error) => void;
  private disposed = false;
  private timer?: ReturnType<typeof setTimeout>;
  private session: Promise<void>;

  // 실행 환경에 맞는 연결을 준비하고 상태 확인을 시작한다.
  constructor(pollStatus = true) {
    this.session = this.connect();
    if (pollStatus)
      void this.session.then(() => this.poll()).catch(() => undefined);
  }

  // 파일 스트리밍에 사용할 동일 오리진 세션 쿠키를 받는다.
  private async connect(): Promise<void> {
    if (isDesktop) return;
    const response = await fetch("/api/session", {
      headers: { "X-ED-Client": "1" },
    });
    if (!response.ok) throw new Error("로컬 서버에 연결하지 못했습니다.");
  }

  // 상태 요청이 겹치지 않도록 응답을 받은 뒤 다음 확인을 예약한다.
  private async poll(): Promise<void> {
    if (this.disposed) return;
    try {
      const status = await this.request<ServerStatus>("status");
      if (this.disposed) return;
      if (status.progress) this.onProgress?.(status.progress);
      this.onUpdate?.(status);
    } catch (error) {
      if (!this.disposed)
        this.onError?.(
          error instanceof Error ? error : new Error(String(error)),
        );
    } finally {
      if (!this.disposed) this.timer = setTimeout(() => void this.poll(), 1000);
    }
  }

  // API 오류를 사용자에게 표시할 수 있는 메시지로 전달한다.
  async request<T>(type: string, payload: unknown = {}): Promise<T> {
    await this.session;
    if(type==="search"){const p=await loadPreferences();payload={showHidden:p.showHidden,showTemporary:p.showTemporary,showRecycleBin:p.showRecycleBin,...(payload as object)};}
    if (this.disposed) throw new Error("파일 엔진 연결이 종료되었습니다.");
    if (isDesktop) {
      const send = (extra?: object) => invoke<T>("ed_request", { kind: type, payload: extra ? { ...(payload as object), ...extra } : payload }).catch((error: unknown) => {
        throw new Error(String(error));
      });
      if (type !== "operation") return send();
      const { action } = payload as FileOperation;
      const transfer = action === "copy" || action === "move";
      return runOperation<T & OperationResult>((conflict) => send(conflict && { conflict }) as Promise<T & OperationResult>, transfer ? action === "move" : undefined);
    }
    const options: RequestInit = {
      method: "POST",
      headers: { "Content-Type": "application/json", "X-ED-Client": "1" },
      body: JSON.stringify(payload),
    };
    let response = await fetch(`/api/${type}`, options);
    if (response.status === 401) {
      await this.connect();
      response = await fetch(`/api/${type}`, options);
    }
    const result = await response.json();
    if (!response.ok)
      throw new Error(result.error || "로컬 서버 요청에 실패했습니다.");
    return result as T;
  }

  // 화면 해제 시 상태 확인 예약을 정리한다.
  dispose(): void {
    this.disposed = true;
    clearTimeout(this.timer);
  }
}

// 연결 폴더의 파일을 미리보기 또는 다운로드 주소로 변환한다.
export function fileUrl(
  rootId: string,
  path: string,
  download = false,
): string {
  if (isDesktop) return convertFileSrc(`${rootId}/${path}`, "edfile");
  return `/api/file?${new URLSearchParams({ rootId, path, ...(download ? { download: "1" } : {}) })}`;
}

// 문서의 글·표·첫 장 그림을 읽는다. 웹 서버에는 해석기가 없어 글자 파일의 앞 256KB만 읽는다.
export async function readDocument(entry: FileEntry): Promise<DocumentContent> {
  if (isDesktop) {
    const { rootId, path } = entry;
    return invoke<DocumentContent>("ed_request", { kind: "documentPreview", payload: { rootId, path } })
      .catch((error: unknown) => { throw new Error(String(error)); });
  }
  const response = await fetch(fileUrl(entry.rootId, entry.path), { headers: { Range: "bytes=0-262143" } });
  if (!response.ok) throw new Error((await response.json()).error || "파일을 읽지 못했습니다.");
  return { blocks: [{ type: "text", text: await response.text() }], truncated: (entry.size ?? 0) > 262144 };
}
