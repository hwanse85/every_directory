import { useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import {
  Archive,
  ClipboardPaste,
  Copy,
  Scissors,
  FolderPlus,
  Pencil,
  Trash2,
  Ellipsis,
  LoaderCircle,
} from "lucide-react";
import {
  copyFiles,
  partlyDoneMessage,
  pasteFiles,
  startCodec,
  writeClipboard,
  isDesktop,
  isMac,
  quickAccess,
  type IndexClient,
} from "../client";
import type {
  FileClipboard,
  FileEntry,
  FileOperation,
  FileProperties,
  FileTool,
  Location,
  OperationResult,
  RenameRule,
  TrashItem,
  ToolRequest,
} from "../types";
import { namesFromList, renamePreview, uniqueName } from "../rename";
import { formatSize } from "./FileIcon";
import { FolderListForm } from "./FolderListForm";
import { Modal } from "./Modal";
import { ImageTools } from "./ImageTools";

// 이름 미리보기에 한 번에 그리는 줄 수. 수천 줄을 모두 그리면 글자를 칠 때마다 멈칫한다.
const PREVIEW_ROWS = 300;

const initialRule: RenameRule = {
  find: "",
  replace: "",
  regex: false,
  caseSensitive: false,
  preserveExtension: true,
  prefix: "",
  suffix: "",
  number: false,
  start: 1,
  padding: 3,
};
// 고른 항목을 모으거나 보내는 작업. 실제 처리는 App이 한곳에서 한다.
export const fileTools: ToolRequest["action"][] = ["collect", "versions", "openWith", "sendZip", "copyQuotedPath", "copyFileUrl", "copyNetworkPath"] satisfies FileTool[];
type ActionDialog =
  | "mkdir"
  | "mkdirs"
  | "mkfile"
  | "rename"
  | "batchRename"
  | "trash"
  | "zip"
  | "unzip"
  | "properties"
  | "trashList"
  | "uuencode"
  | "uudecode";

// 탐색창의 파일 작업과 일괄 이름 변경 미리보기를 제공한다.
export function FileActions({
  client,
  entries,
  location,
  disabled,
  active,
  clipboard,
  onClipboard,
  onChanged,
  onMessage,
  onPreview,
  onSelectAll,
  toolRequest,
  onMore,
  scope = "explorer",
  selectionOnly = false,
  extra,
  onCreated,
  onRename,
  onFileTool,
}: {
  client: IndexClient;
  entries: FileEntry[];
  location: Location;
  disabled: boolean;
  active: boolean;
  clipboard?: FileClipboard;
  onClipboard: (value?: FileClipboard) => void;
  onChanged: () => void;
  onMessage: (message: string, error?: boolean) => void;
  onPreview: (entry: FileEntry) => void;
  onSelectAll: () => void;
  toolRequest?: ToolRequest;
  onMore: (x: number, y: number) => void;
  scope?: "explorer" | "search";
  selectionOnly?: boolean;
  extra?: ReactNode;
  onCreated?: (name: string, rename?: boolean) => void;
  // 주면 이름 바꾸기와 새 폴더·파일·압축을 대화상자 없이 목록 안에서 처리한다.
  onRename?: (entry: FileEntry) => void;
  onFileTool?: (action: FileTool, entries: FileEntry[]) => void;
}) {
  const [imageTool, setImageTool] = useState<"resizeImages" | "ocr">();
  const handledTool = useRef<number | undefined>(undefined);
  const pendingTool = useRef<{ id: number; location: string } | undefined>(
    undefined,
  );
  const [dialog, setDialog] = useState<ActionDialog>();
  const [name, setName] = useState("");
  const [rule, setRule] = useState<RenameRule>(initialRule);
  // 일괄 이름 변경을 규칙 대신 붙여넣은 이름 목록으로 할 때의 내용
  const [listMode, setListMode] = useState(false);
  const [nameList, setNameList] = useState("");
  const [namesCopied, setNamesCopied] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [properties, setProperties] = useState<FileProperties>();
  const [trash, setTrash] = useState<TrashItem[]>([]);
  const toolbar = useRef<HTMLDivElement>(null);
  const [compact, setCompact] = useState(false);
  const [dense, setDense] = useState(false);
  const selected = entries.map(({ rootId, path }) => ({ rootId, path }));
  // 탐색 전용 위치(이 PC)의 항목은 앱 휴지통 대신 운영체제 휴지통으로 보낸다.
  const systemTrash = entries.some((entry) => entry.rootId.startsWith("pc:"));
  // 바꿀 이름을 미리 계산한다. 수천 개를 골라도 규칙이나 목록이 바뀔 때만 다시 계산한다.
  const [preview, previewError] = useMemo<[string[], string]>(() => {
    if (dialog !== "batchRename") return [[], ""];
    try {
      return [listMode ? namesFromList(entries, nameList, rule.preserveExtension) : renamePreview(entries, rule), ""];
    } catch (cause) {
      return [[], cause instanceof Error ? cause.message : String(cause)];
    }
  }, [dialog, listMode, entries, nameList, rule]);

  // 선택 항목을 탐색창 사이에서 공유하는 파일 클립보드에 담는다.
  async function copy(cut: boolean): Promise<void> {
    if (!entries.length || disabled || busy) return;
    setBusy(true);
    try {
      if (isDesktop) await copyFiles(selected, cut);
      onClipboard({ entries: selected, cut });
      onMessage(
        `${entries.length}개 항목 ${cut ? "잘라내기" : "복사"} · 대상 폴더에서 붙여넣으세요.`,
      );
    } catch (cause) {
      onMessage(String(cause), true);
    } finally {
      setBusy(false);
    }
  }

  // 파일 작업 완료 후 목록과 선택 상태를 갱신하고 결과를 돌려준다. 실패하면 undefined다.
  async function perform(
    request: FileOperation,
    message: string | ((result: OperationResult) => string),
    close = true,
  ): Promise<OperationResult | undefined> {
    if (busy || disabled) return;
    setBusy(true);
    setError("");
    try {
      const result = (await client.request<OperationResult>("operation", request)) ?? {};
      if (
        isDesktop &&
        request.action === "open" &&
        request.entries?.length === 1
      ) {
        void quickAccess("opened", { location: request.entries[0] }).catch(
          (cause) =>
            onMessage(
              `열기는 완료했지만 기록 저장에 실패했습니다: ${String(cause)}`,
              true,
            ),
        );
      }
      if (!["open", "reveal"].includes(request.action)) onChanged();
      if (close) setDialog(undefined);
      onMessage(typeof message === "string" ? message : message(result));
      return result;
    } catch (cause) {
      const message =
        cause instanceof Error ? cause.message : "파일 작업에 실패했습니다.";
      if (message.includes(partlyDoneMessage)) {
        // 일부만 끝났으면 고른 항목이 이미 바뀌었다. 창을 닫고 되돌리기 단추가 있는 알림으로 알린다.
        onChanged();
        setDialog(undefined);
      } else setError(message);
      onMessage(message, true);
    } finally {
      setBusy(false);
    }
  }

  // 공유 클립보드의 항목을 현재 탐색 폴더에 복사하거나 이동한다.
  async function paste(): Promise<void> {
    const destination=selectionOnly?(entries.length===1&&entries[0].kind==="directory"?{rootId:entries[0].rootId,path:entries[0].path}:undefined):location;
    if(!destination){onMessage("붙여넣을 폴더 하나를 선택해 주세요.",true);return;}
    if (isDesktop) {
      if (busy || disabled) return;
      setBusy(true);
      setError("");
      try {
        const result = await pasteFiles(destination, clipboard);
        if (result.cut) onClipboard(undefined);
        onChanged();
        // 글이나 캡처한 그림은 새 파일로 만들고, 목록에서 이름을 바로 고치게 한다.
        const created = result.created ? result.names?.[0] : undefined;
        if (created) onCreated?.(created, true);
        onMessage(created ? `클립보드 내용을 ‘${created}’ 파일로 붙여넣었습니다.${onCreated ? " 이름을 바로 입력할 수 있습니다." : ""}` : "붙여넣기를 완료했습니다.");
      } catch (cause) {
        setError(String(cause));
        onMessage(String(cause), true);
      } finally {
        setBusy(false);
      }
      return;
    }
    if (!clipboard) return;
    const complete = await perform(
      {
        action: clipboard.cut ? "move" : "copy",
        entries: clipboard.entries,
        destination,
      },
      "붙여넣기를 완료했습니다.",
    );
    if (complete && clipboard.cut) onClipboard(undefined);
  }

  // 읽기 전용 속성 또는 앱 휴지통 목록을 불러온다.
  async function loadDetails(
    next: "properties" | "trashList",
    hash = false,
  ): Promise<void> {
    setBusy(true);
    setError("");
    try {
      if (next === "trashList")
        setTrash(await client.request<TrashItem[]>("trash"));
      else
        setProperties(
          await client.request<FileProperties>("operation", {
            action: hash ? "hash" : "properties",
            entries: selected,
          }),
        );
    } catch (cause) {
      setError(
        cause instanceof Error ? cause.message : "정보를 읽을 수 없습니다.",
      );
    } finally {
      setBusy(false);
    }
  }

  // 작업별 입력값을 준비하고 대화상자를 연다. 목록 안 편집을 쓰면 이름을 묻지 않고 바로 처리한다.
  function show(next: ActionDialog): void {
    if (onRename && next === "rename") {
      if (entries.length === 1 && !busy) onRename(entries[0]);
      return;
    }
    if (disabled || busy) return;
    // 검색 결과는 만든 항목이 목록에 나오지 않으므로 이름을 묻는 대화상자를 그대로 쓴다.
    if (onRename && !selectionOnly && (next === "mkdir" || next === "mkfile" || next === "zip" || next === "unzip")) {
      void createNamed(next);
      return;
    }
    setError("");
    setProperties(undefined);
    setListMode(false);
    setNamesCopied(false);
    setNameList(entries.map((entry) => entry.name).join("\n"));
    setDialog(next);
    setName(
      next === "mkfile"
        ? "새 파일.txt"
        : next === "mkdir"
          ? "새 폴더"
          : next === "zip"
            ? (entries.length === 1
                ? entries[0].name.replace(/\.[^.]+$/, "")
                : "압축파일") + ".zip"
            : next === "unzip"
              ? entries[0]?.name.replace(/\.zip$/i, "") || "압축해제"
              : next === "uuencode"
                ? `${entries[0]?.name ?? ""}${entries[0]?.kind === "directory" ? ".zip" : ""}.uue`
                : next === "uudecode"
                  ? entries[0]?.name.replace(/\.(uue|uu|txt)$/i, "") || "디코딩 결과"
                  : entries[0]?.name || "",
    );
    if (next === "properties" || next === "trashList") void loadDetails(next);
  }

  // 이름의 버전 숫자나 날짜를 하나 올린 사본을 만들고 목록에서 선택한다.
  async function nextVersion(): Promise<void> {
    const result = await perform({ action: "nextVersion", entries: selected }, ({ names = [] }) =>
      names.length === 1 ? `새 버전 ‘${names[0]}’을(를) 만들었습니다.` : `새 버전 ${names.length}개를 만들었습니다.`);
    if (result?.names?.length === 1) onCreated?.(result.names[0]);
  }

  // 목록에 적은 폴더를 한 번에 만들고 첫 폴더를 선택한다.
  async function createFolders(names: string[]): Promise<void> {
    const result = await perform({ action: "mkdirs", destination: location, names }, ({ count = 0, existing = 0 }) =>
      `폴더 ${count.toLocaleString()}개를 만들었습니다.${existing ? ` 이미 있던 ${existing.toLocaleString()}개는 그대로 두었습니다.` : ""}`);
    if (result?.names?.length) onCreated?.(result.names[0]);
  }

  // Windows 탐색기처럼 겹치지 않는 기본 이름으로 바로 만들고, 만든 항목의 이름을 목록에서 고치게 한다.
  async function createNamed(action: "mkdir" | "mkfile" | "zip" | "unzip"): Promise<void> {
    if ((action === "zip" || action === "unzip") && !entries.length) return;
    const base =
      action === "mkdir"
        ? "새 폴더"
        : action === "mkfile"
          ? "새 파일.txt"
          : action === "zip"
            ? (entries.length === 1 ? entries[0].name.replace(/\.[^.]+$/, "") : "압축파일") + ".zip"
            : entries[0].name.replace(/\.zip$/i, "") || "압축해제";
    setBusy(true);
    let taken: string[] = [];
    try {
      taken = (await client.request<FileEntry[]>("list", location)).map((entry) => entry.name);
    } catch {
      // 목록을 못 읽으면 기본 이름으로 시도하고, 겹치면 서버가 알려 준다.
    } finally {
      setBusy(false);
    }
    const next = uniqueName(base, taken, action === "mkdir" || action === "unzip");
    const messages = { mkdir: "새 폴더를 만들었습니다.", mkfile: "새 텍스트 파일을 만들었습니다.", zip: "ZIP 파일로 압축했습니다.", unzip: "압축을 풀었습니다." };
    if (await perform({ action, entries: selected, destination: location, name: next, rule }, `${messages[action]} 이름을 바로 입력할 수 있습니다.`))
      onCreated?.(next, true);
  }

  useEffect(() => {
    if (!toolRequest || handledTool.current === toolRequest.id) return;
    const key = JSON.stringify(location);
    if (pendingTool.current?.id !== toolRequest.id)
      pendingTool.current = { id: toolRequest.id, location: key };
    if (pendingTool.current.location !== key) {
      handledTool.current = toolRequest.id;
      return;
    }
    // 목록 안 이름 바꾸기는 목록을 다시 읽는 중에도 바로 시작한다.
    if (onRename && toolRequest.action === "rename") {
      handledTool.current = toolRequest.id;
      if (entries.length === 1) onRename(entries[0]);
      else onMessage("이름을 바꿀 항목 하나를 선택해 주세요.", true);
      return;
    }
    // 인덱스 갱신 중 들어온 메뉴 요청을 소비하지 않고 같은 위치의 목록이 준비되면 실행한다.
    if (disabled || busy) return;
    handledTool.current = toolRequest.id;
    const action = toolRequest.action;
    if (
      ![
        "copy",
        "cut",
        "paste",
        "resizeImages",
        "ocr",
        "preview",
        "open",
        "reveal",
        "duplicate",
        "nextVersion",
        "hash",
        "mkdir",
        "mkdirs",
        "mkfile",
        "rename",
        "batchRename",
        "trash",
        "zip",
        "unzip",
        "properties",
        "trashList",
        "uuencode",
        "uudecode",
        ...fileTools,
      ].includes(action)
    )
      return;
    if (
      !["trashList", "mkdir", "mkdirs", "mkfile", "paste"].includes(action) &&
      !entries.length
    ) {
      onMessage("활성 탐색창에서 파일을 먼저 선택해 주세요.", true);
      return;
    }
    if (action === "copy" || action === "cut") copy(action === "cut");
    else if (action === "paste") void paste();
    else if (action === "nextVersion") void nextVersion();
    else if (fileTools.includes(action)) onFileTool?.(action as FileTool, entries);
    else if (action === "resizeImages" || action === "ocr")
      setImageTool(action);
    else if (action === "preview") {
      if (entries.length === 1 && entries[0].kind === "file")
        onPreview(entries[0]);
      else onMessage("미리볼 파일 하나를 선택해 주세요.", true);
    } else if (action === "open" || action === "reveal") {
      if (entries.length === 1)
        void perform(
          { action, entries: selected },
          "기본 앱 또는 탐색기를 열었습니다.",
        );
      else onMessage("파일 하나를 선택해 주세요.", true);
    } else if (action === "duplicate")
      void perform(
        { action, entries: selected },
        "같은 폴더에 사본을 만들었습니다.",
      );
    else if (action === "hash") {
      setDialog("properties");
      setProperties(undefined);
      void loadDetails("properties", true);
    } else if (
      [
        "mkdir",
        "mkdirs",
        "mkfile",
        "rename",
        "batchRename",
        "trash",
        "zip",
        "unzip",
        "properties",
        "trashList",
        "uuencode",
        "uudecode",
      ].includes(action)
    ) {
      if ((action === "uuencode" || action === "uudecode") && (entries.length !== 1 || (action === "uudecode" && entries[0].kind !== "file")))
        onMessage(action === "uuencode" ? "인코딩할 파일이나 폴더 하나를 선택해 주세요." : "디코딩할 uuencode 파일 하나를 선택해 주세요.", true);
      else show(action as ActionDialog);
    }
  }, [toolRequest, disabled, busy, entries, location.rootId, location.path]);

  useEffect(() => {
    // 좁으면 Windows 11 명령 막대처럼 보조 명령은 아이콘만, 더 좁으면 모든 이름을 숨긴다.
    const observer = new ResizeObserver(([entry]) => {
      setCompact(entry.contentRect.width < 560);
      setDense(entry.contentRect.width < 820);
    });
    if (toolbar.current) observer.observe(toolbar.current);
    return () => observer.disconnect();
  }, []);

  useEffect(() => {
    // 활성 탐색창에서만 파일 작업 단축키를 처리한다.
    function shortcuts(event: KeyboardEvent): void {
      const target = event.target instanceof Element ? event.target : undefined;
      if (
        event.defaultPrevented ||
        event.isComposing || event.keyCode === 229 ||
        (scope==="search"?!target?.closest(".search-panel"):!!target?.closest(".search-panel")) ||
        !!target?.closest('[role="menu"]') ||
        !active ||
        document.querySelector("dialog[open]") ||
        target?.closest(
          'input:not([type="checkbox"]),textarea,select,[contenteditable=true]',
        )
      )
        return;
      if (event.key === " " && target?.matches('input[type="checkbox"]'))
        return;
      const modifier = event.metaKey || event.ctrlKey;
      // 목록을 다시 읽는 중에도 F2는 받는다. 무시되면 이어서 누른 Ctrl+V가 파일 붙여넣기로 가 버린다.
      if (event.key === "F2" && !modifier && !event.altKey && onRename && entries.length === 1 && !busy) {
        event.preventDefault();
        onRename(entries[0]);
        return;
      }
      if (disabled || busy) return;
      const key = event.key.toLowerCase();
      if (event.altKey && event.key === "Enter" && entries.length) {
        event.preventDefault();
        show("properties");
      } else if (!selectionOnly && modifier && event.shiftKey && key === "n") {
        event.preventDefault();
        show("mkdir");
      } else if (modifier && !event.shiftKey && key === "d" && entries.length) {
        event.preventDefault();
        void perform(
          { action: "duplicate", entries: selected },
          "사본을 만들었습니다.",
        );
      } else if (isDesktop && modifier && event.shiftKey && key === "d" && entries.length) {
        event.preventDefault();
        void nextVersion();
      } else if (isDesktop && modifier && !event.shiftKey && key === "b" && entries.length) {
        event.preventDefault();
        onFileTool?.("collect", entries);
      } else if (modifier && !event.shiftKey && key === "i" && entries.length) {
        event.preventDefault();
        show("properties");
      } else if(event.key==="Insert"&&event.ctrlKey&&!event.shiftKey&&!event.altKey){
        event.preventDefault();void copy(false);
      } else if(event.key==="Insert"&&event.shiftKey&&!modifier&&!event.altKey){
        event.preventDefault();void paste();
      } else if (
        modifier &&
        !event.shiftKey &&
        ["c", "x", "v", "a"].includes(key)
      ) {
        event.preventDefault();
        if (key === "c") copy(false);
        if (key === "x") copy(true);
        if (key === "v") void paste();
        if (key === "a") onSelectAll();
      } else if (event.key === "F2" && entries.length === 1) {
        event.preventDefault();
        show("rename");
      } else if (
        (event.key === "Delete" || (event.key === "Backspace" && modifier)) &&
        entries.length
      ) {
        event.preventDefault();
        show("trash");
      } else if (
        event.key === " " &&
        entries.length === 1 &&
        entries[0].kind === "file"
      ) {
        event.preventDefault();
        onPreview(entries[0]);
      }
    }
    window.addEventListener("keydown", shortcuts);
    return () => window.removeEventListener("keydown", shortcuts);
  }, [active, disabled, busy, entries, clipboard, location,scope,selectionOnly,onRename,onFileTool]);

  // 현재 입력을 실제 서버 파일 작업으로 적용한다.
  async function submit(): Promise<void> {
    if (!dialog || dialog === "properties" || dialog === "trashList" || dialog === "mkdirs") return;
    if (dialog === "uuencode" || dialog === "uudecode") {
      // 인코딩·디코딩은 백그라운드 작업으로 넘기고 창을 바로 닫는다. 진행률은 아래 상태 막대에 보인다.
      if (!isDesktop) { setError("UU 인코딩·디코딩은 데스크톱 앱에서 쓸 수 있습니다."); return; }
      setBusy(true);
      setError("");
      try {
        await startCodec(dialog, selected[0], name.trim());
        setDialog(undefined);
        onMessage(`${dialog === "uuencode" ? "인코딩" : "디코딩"}을 백그라운드에서 시작했습니다. 진행 상황은 창 아래 상태 막대에서 볼 수 있습니다.`);
      } catch (cause) {
        setError(String(cause));
      } finally {
        setBusy(false);
      }
      return;
    }
    const creates = ["mkdir", "mkfile", "zip", "unzip"].includes(dialog);
    const done = await perform(
      { action: dialog, entries: selected, destination: location, name, rule, names: dialog === "batchRename" && listMode ? preview : undefined },
      dialog === "trash"
        ? `${systemTrash ? "운영체제" : "앱"} 휴지통으로 이동했습니다. 휴지통에서 복원할 수 있습니다.`
        : dialog === "batchRename" ? `${changed}개 항목의 이름을 바꿨습니다.` : "파일 작업을 완료했습니다.",
    );
    // 탐색기처럼 새로 만든 폴더·파일·압축 결과를 목록에서 선택하도록 이름을 알린다.
    if (done && creates) onCreated?.(name.trim());
  }

  const blocked = disabled || busy;
  const changed = preview.filter((name, index) => name !== entries[index]?.name).length;
  const titles: Record<ActionDialog, string> = {
    mkdir: "새 폴더",
    mkdirs: "여러 폴더 만들기",
    mkfile: "새 텍스트 파일",
    rename: "이름 변경",
    batchRename: "일괄 이름 변경",
    trash: "휴지통으로 이동",
    zip: "ZIP 압축",
    unzip: "ZIP 압축 풀기",
    properties: "파일 속성",
    trashList: "앱 휴지통",
    uuencode: "UU 인코딩",
    uudecode: "UU 디코딩",
  };
  return (
    <>
      <div
        ref={toolbar}
        className={`file-action-bar ${compact ? "compact" : ""} ${dense ? "dense" : ""}`}
        aria-label="파일 작업"
        hidden={selectionOnly&&!entries.length}
      >
        {!selectionOnly && <button
          disabled={blocked}
          onClick={() => show("mkdir")}
          title="새 폴더"
        >
          <FolderPlus size={14} />
          <span>새 폴더</span>
        </button>}
        <button
          disabled={blocked || !entries.length}
          onClick={() => copy(false)}
          title="복사 · Ctrl/⌘ C"
        >
          <Copy size={14} />
          <span>복사</span>
        </button>
        <button
          disabled={blocked || !entries.length}
          onClick={() => copy(true)}
          title="잘라내기 · Ctrl/⌘ X"
        >
          <Scissors size={14} />
          <span>잘라내기</span>
        </button>
        <button
          disabled={blocked || (!isDesktop && !clipboard) || (selectionOnly&&(entries.length!==1||entries[0]?.kind!=="directory"))}
          onClick={() => void paste()}
          title={selectionOnly?"선택한 폴더에 붙여넣기 · Ctrl/⌘ V":"붙여넣기 · Ctrl/⌘ V"}
        >
          <ClipboardPaste size={14} />
          <span>붙여넣기</span>
        </button>
        <button
          disabled={(onRename ? busy : blocked) || entries.length !== 1}
          onClick={() => show("rename")}
          title={`${isMac ? "이름 변경" : "이름 바꾸기"} · F2`}
        >
          <Pencil size={14} />
          <span>{isMac ? "이름 변경" : "이름 바꾸기"}</span>
        </button>
        <button
          disabled={blocked || !entries.length}
          onClick={() => show("trash")}
          title="휴지통으로 이동 · Delete"
        >
          <Trash2 size={14} />
          <span>삭제</span>
        </button>
        <button
          disabled={blocked || !entries.length}
          onClick={() => show("zip")}
          title="ZIP 압축"
        >
          <Archive size={14} />
          <span>압축</span>
        </button>
        {extra}
        <button
          aria-label="추가 파일 도구"
          title="모든 파일 작업"
          disabled={blocked}
          onClick={(event) => {
            const rect = event.currentTarget.getBoundingClientRect();
            onMore(rect.right - 320, rect.bottom + 6);
          }}
        >
          <Ellipsis size={17} />
          <span>도구</span>
        </button>
        {busy && <LoaderCircle size={14} className="spin" />}
      </div>
      {imageTool && (
        <ImageTools
          action={imageTool}
          entries={entries}
          location={location}
          client={client}
          onClose={() => setImageTool(undefined)}
          onChanged={onChanged}
          onMessage={onMessage}
        />
      )}
      {dialog && (
        <Modal
          title={titles[dialog]}
          subtitle={
            dialog === "trashList"
              ? "이 앱에서 삭제한 항목을 원래 위치로 복원합니다."
              : dialog === "mkdirs"
                ? "엑셀이나 메모에 적은 폴더 구조를 지금 폴더에 한 번에 만듭니다."
                : `${entries.length}개 선택 · ${location.path || "연결 폴더"}`
          }
          onClose={() => {
            if (!busy) setDialog(undefined);
          }}
          wide={dialog === "batchRename" || dialog === "mkdirs"}
        >
          <div className="modal-content operation-dialog">
            {error && (
              <p role="alert" className="error-text">
                {error}
              </p>
            )}
            {dialog === "mkdirs" ? (
              <FolderListForm client={client} location={location} busy={busy} onCreate={(folders) => void createFolders(folders)} />
            ) : dialog === "batchRename" ? (
              <>
                {isDesktop && (
                  <div className="rename-modes" role="group" aria-label="새 이름을 정하는 방법">
                    <button aria-pressed={!listMode} onClick={() => setListMode(false)}>규칙으로</button>
                    <button aria-pressed={listMode} onClick={() => setListMode(true)}>목록으로</button>
                  </div>
                )}
                {listMode ? <>
                  <div className="rename-list">
                    <textarea
                      autoFocus
                      aria-label="새 이름 목록"
                      rows={7}
                      spellCheck={false}
                      value={nameList}
                      onFocus={(event) => event.target.select()}
                      onChange={(event) => setNameList(event.target.value)}
                    />
                    <p>엑셀에서 정리한 이름을 붙여넣으세요. 한 줄이 파일 하나이고 아래 표의 순서대로 바꿉니다. ‘현재 이름’과 ‘새 이름’ 두 칸을 함께 붙여넣으면 이름이 맞는 항목만 바꿉니다.</p>
                  </div>
                  <div className="rename-options">
                    <label>
                      <input type="checkbox" checked={rule.preserveExtension} onChange={(event) => setRule({ ...rule, preserveExtension: event.target.checked })} />
                      확장자 유지
                    </label>
                    <button className="text-button" onClick={() => void writeClipboard(entries.map((entry) => entry.name).join("\n")).then(() => setNamesCopied(true), (cause) => setError(String(cause)))}>
                      {namesCopied ? "복사했습니다. 엑셀에 붙여넣어 고치세요" : "현재 이름 복사"}
                    </button>
                  </div>
                </> : <>
                <div className="rename-inputs">
                  <label>
                    찾기
                    <input
                      aria-label="일괄 이름 찾기"
                      value={rule.find}
                      onChange={(event) =>
                        setRule({ ...rule, find: event.target.value })
                      }
                    />
                  </label>
                  <label>
                    바꾸기
                    <input
                      aria-label="일괄 이름 바꾸기"
                      value={rule.replace}
                      onChange={(event) =>
                        setRule({ ...rule, replace: event.target.value })
                      }
                    />
                  </label>
                  <label>
                    접두사
                    <input
                      aria-label="이름 접두사"
                      value={rule.prefix}
                      onChange={(event) =>
                        setRule({ ...rule, prefix: event.target.value })
                      }
                    />
                  </label>
                  <label>
                    접미사
                    <input
                      aria-label="이름 접미사"
                      value={rule.suffix}
                      onChange={(event) =>
                        setRule({ ...rule, suffix: event.target.value })
                      }
                    />
                  </label>
                </div>
                <div className="rename-options">
                  <label>
                    <input
                      type="checkbox"
                      checked={rule.regex}
                      onChange={(event) =>
                        setRule({ ...rule, regex: event.target.checked })
                      }
                    />
                    RE2 정규식 · $1 캡처
                  </label>
                  <label>
                    <input
                      type="checkbox"
                      checked={rule.caseSensitive}
                      onChange={(event) =>
                        setRule({
                          ...rule,
                          caseSensitive: event.target.checked,
                        })
                      }
                    />
                    대소문자
                  </label>
                  <label>
                    <input
                      type="checkbox"
                      checked={rule.preserveExtension}
                      onChange={(event) =>
                        setRule({
                          ...rule,
                          preserveExtension: event.target.checked,
                        })
                      }
                    />
                    확장자 유지
                  </label>
                  <label>
                    <input
                      type="checkbox"
                      checked={rule.number}
                      onChange={(event) =>
                        setRule({ ...rule, number: event.target.checked })
                      }
                    />
                    번호 추가
                  </label>
                  {rule.number && (
                    <>
                      <label>
                        시작
                        <input
                          aria-label="시작 번호"
                          type="number"
                          min="0"
                          max="1000000"
                          value={rule.start}
                          onChange={(event) =>
                            setRule({
                              ...rule,
                              start: Number(event.target.value),
                            })
                          }
                        />
                      </label>
                      <label>
                        자릿수
                        <input
                          aria-label="번호 자릿수"
                          type="number"
                          min="1"
                          max="8"
                          value={rule.padding}
                          onChange={(event) =>
                            setRule({
                              ...rule,
                              padding: Number(event.target.value),
                            })
                          }
                        />
                      </label>
                    </>
                  )}
                </div>
                </>}
                {previewError && (
                  <p role="alert" className="error-text">
                    {previewError}
                  </p>
                )}
                <div className="rename-preview">
                  <table>
                    <thead>
                      <tr>
                        <th>현재 이름</th>
                        <th>변경할 이름</th>
                      </tr>
                    </thead>
                    <tbody>
                      {entries.slice(0, PREVIEW_ROWS).map((entry, index) => (
                        <tr key={entry.id} className={preview[index] === entry.name ? "unchanged" : undefined}>
                          <td>{entry.name}</td>
                          <td>{preview[index] || "—"}</td>
                        </tr>
                      ))}
                    </tbody>
                  </table>
                </div>
                {entries.length > PREVIEW_ROWS && <p className="modal-footnote">처음 {PREVIEW_ROWS}개만 보입니다. 나머지 {(entries.length - PREVIEW_ROWS).toLocaleString()}개도 함께 바뀝니다.</p>}
              </>
            ) : dialog === "trash" ? (
              <>
                <p>
                  선택한 {entries.length}개 항목을 {systemTrash ? "운영체제 휴지통" : "앱 휴지통"}으로 이동합니다.
                </p>
                <ul className="operation-files">
                  {entries.slice(0, 12).map((entry) => (
                    <li key={entry.id}>{entry.name}</li>
                  ))}
                </ul>
                <p className="modal-footnote">
                  {systemTrash
                    ? `색인하지 않은 위치라 ${isMac ? "macOS 휴지통" : "Windows 휴지통"}으로 보냅니다. 휴지통에서 복원할 수 있습니다.`
                    : "각 연결 폴더의 .every-directory-trash에 보관됩니다. 추가 도구의 앱 휴지통에서 복원할 수 있습니다."}
                  {isDesktop && ` 바로 되돌리려면 ${isMac ? "⌘Z" : "Ctrl+Z"}를 누르세요.`}
                </p>
              </>
            ) : dialog === "trashList" ? (
              <div className="trash-list">
                {!busy && !trash.length && <p>휴지통이 비어 있습니다.</p>}
                {trash.map((item) => (
                  <div key={item.id}>
                    <span>
                      <strong>{item.name}</strong>
                      <small>
                        {item.path} ·{" "}
                        {new Date(item.deletedAt).toLocaleString("ko-KR")}
                      </small>
                    </span>
                    <button
                      className="button secondary small"
                      disabled={blocked}
                      onClick={async () => {
                        if (
                          await perform(
                            { action: "restore", trashId: item.id },
                            "원래 위치로 복원했습니다.",
                            false,
                          )
                        )
                          await loadDetails("trashList");
                      }}
                    >
                      복원
                    </button>
                  </div>
                ))}
              </div>
            ) : dialog === "properties" ? (
              properties && (
                <div className="properties-list">
                  {properties.cached && (
                    <p className="modal-footnote">
                      폴더 크기와 항목 수는 저장된 인덱스 기준입니다.{" "}
                      {properties.indexedAt
                        ? `최근 갱신: ${new Date(properties.indexedAt).toLocaleString("ko-KR")}`
                        : ""}
                    </p>
                  )}
                  {properties.partial && (
                    <p className="modal-footnote">항목이 많아 10초 동안 센 만큼만 보여 줍니다. 실제 크기는 더 큽니다.</p>
                  )}
                  <p>
                    <strong>경로</strong>
                    <span>{properties.path}</span>
                  </p>
                  <p>
                    <strong>내용</strong>
                    <span>
                      파일 {properties.files}개 · 폴더 {properties.directories}
                      개
                    </span>
                  </p>
                  <p>
                    <strong>크기</strong>
                    <span>
                      {formatSize(properties.bytes)} (
                      {properties.bytes.toLocaleString()} 바이트)
                    </span>
                  </p>
                  <p>
                    <strong>수정일</strong>
                    <span>
                      {new Date(properties.modified).toLocaleString("ko-KR")}
                    </span>
                  </p>
                  {properties.editor && (
                    <p>
                      <strong>편집 중</strong>
                      <span>{properties.editor}</span>
                    </p>
                  )}
                  {entries[0]?.kind === "file" && (
                    <>
                      <button
                        className="button secondary small"
                        disabled={busy}
                        onClick={() => void loadDetails("properties", true)}
                      >
                        SHA-256 계산
                      </button>
                      {properties.sha256 && <pre>{properties.sha256}</pre>}
                    </>
                  )}
                </div>
              )
            ) : (
              <form
                id="file-operation-form"
                onSubmit={(event) => {
                  event.preventDefault();
                  void submit();
                }}
              >
                <label className="operation-name">
                  {dialog === "unzip" ? "새 압축 해제 폴더" : dialog === "uuencode" || dialog === "uudecode" ? "만들 파일 이름" : "이름"}
                  <input
                    data-autofocus
                    aria-label="작업 이름"
                    value={name}
                    onChange={(event) => setName(event.target.value)}
                  />
                </label>
                <p className="modal-footnote">
                  {dialog === "uuencode"
                    ? `${entries[0]?.kind === "directory" ? "폴더는 ZIP 하나로 묶은 뒤 " : ""}텍스트(uuencode)로 바꿔 같은 폴더에 만듭니다. 백그라운드에서 실행하며 진행률은 창 아래 상태 막대에 표시합니다. `
                    : dialog === "uudecode"
                      ? "uuencode 텍스트(begin~end)를 원래 파일로 되돌려 같은 폴더에 만듭니다. 메일 머리글 같은 앞뒤 글은 건너뜁니다. 진행률은 창 아래 상태 막대에 표시합니다. "
                      : ""}
                  같은 이름이 있으면 작업을 중단합니다.
                  {dialog === "unzip"
                    ? ` ZIP 해제: 최대 10,000개·${isDesktop ? "500MB" : "2GB"}.`
                    : ""}
                </p>
              </form>
            )}
            {busy && (
              <p className="operation-progress" role="status">
                <LoaderCircle className="spin" size={16} />
                작업 중입니다. 완료 후 목록을 갱신합니다.
              </p>
            )}
            {!["properties", "trashList", "mkdirs"].includes(dialog) && (
              <button
                className={`button ${dialog === "trash" ? "danger" : "primary"} full-width`}
                disabled={
                  blocked ||
                  !!previewError ||
                  (dialog === "batchRename" && !changed)
                }
                onClick={() => void submit()}
              >
                {busy
                  ? "처리 중"
                  : dialog === "batchRename"
                    ? `미리보기대로 적용${changed ? ` (${changed}개)` : ""}`
                    : dialog === "uuencode" || dialog === "uudecode"
                      ? `백그라운드에서 ${titles[dialog].slice(3)} 시작`
                      : titles[dialog]}
              </button>
            )}
          </div>
        </Modal>
      )}
    </>
  );
}
