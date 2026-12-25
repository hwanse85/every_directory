import { useEffect, useMemo, useState } from "react";
import { ClipboardCopy, Copy, Download, Eye, FileArchive, FileQuestion, FolderInput, FolderOpen, LoaderCircle, Mail, PackageOpen, X } from "lucide-react";
import { localDay } from "../clipTime";
import { copyFiles, quickAccess, writeClipboard, zipToClipboard, type IndexClient } from "../client";
import { exportEntries } from "../export";
import { locationLabel, locationPath } from "../paths";
import { uniqueName } from "../rename";
import type { ConnectedRoot, Favorite, FileEntry, Location, OperationResult } from "../types";
import { formatSize } from "./FileIcon";
import { FileRow } from "./FileRow";
import { Modal } from "./Modal";

// 여러 폴더에서 담아 둔 항목을 한 번에 메일에 붙이거나 한 폴더로 모은다.
export function Basket({ client, items, roots, target, onItems, onChanged, onMessage, onReveal, onPreview, onClose }: {
  client: IndexClient;
  items: Favorite[];
  roots: ConnectedRoot[];
  // 복사·이동·압축 파일을 만들 폴더(활성 탐색창이 보는 폴더)
  target?: { location: Location; label: string };
  onItems: (items: Favorite[]) => void;
  onChanged: () => void;
  onMessage: (message: string) => void;
  onReveal: (entry: FileEntry) => void;
  onPreview: (entry: FileEntry) => void;
  onClose: () => void;
}) {
  const [found, setFound] = useState<Map<string, FileEntry>>();
  const [busy, setBusy] = useState("");
  const [error, setError] = useState("");
  const key = ({ rootId, path }: Location) => `${rootId}:${path}`;
  // 담은 뒤 옮기거나 지운 항목이 있을 수 있어 창을 열 때마다 지금 상태를 읽는다.
  useEffect(() => {
    let alive = true;
    client.request<(FileEntry | null)[]>("entries", items.map(({ rootId, path }) => ({ rootId, path }))).then(
      (list) => { if (alive) setFound(new Map(list.flatMap((entry) => (entry ? [[key(entry), entry]] : [])))); },
      (cause) => { if (alive) setError(String(cause)); },
    );
    return () => { alive = false; };
  }, [client, items]);
  const entries = useMemo(() => items.flatMap((item) => found?.get(key(item)) ?? []), [items, found]);
  const missing = found ? items.filter((item) => !found.has(key(item))) : [];
  const locations = entries.map(({ rootId, path }) => ({ rootId, path }));
  const bytes = entries.reduce((sum, entry) => sum + (entry.kind === "file" ? entry.size ?? 0 : 0), 0);
  const folders = entries.filter((entry) => entry.kind === "directory").length;
  const blocked = !!busy || !entries.length;

  // 모음에서 항목을 빼거나 모두 비운다. 원본 파일은 그대로다.
  async function discard(removed?: Location[]) {
    setError("");
    try {
      const access = removed
        ? await quickAccess("discard", { locations: removed.map(({ rootId, path }) => ({ rootId, path })) })
        : await quickAccess("clearBasket");
      onItems(access.basket);
    } catch (cause) {
      setError(String(cause));
    }
  }
  // 작업이 끝나면 창을 닫아 완료 알림(실행 취소 단추)이 보이게 한다.
  async function run(label: string, work: () => Promise<string | undefined>) {
    setBusy(label);
    setError("");
    try {
      const message = await work();
      if (!message) return;
      onClose();
      onMessage(message);
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : String(cause));
    } finally {
      setBusy("");
    }
  }
  // 담은 항목을 활성 탐색창의 폴더로 복사하거나 옮긴다.
  const transfer = (action: "copy" | "move") => run(action === "copy" ? "복사하는 중" : "옮기는 중", async () => {
    const result = await client.request<OperationResult>("operation", { action, entries: locations, destination: target!.location });
    onChanged();
    const count = result.count ?? locations.length;
    const place = `‘${target!.label}’(으)로`;
    if (action === "copy") return `${count}개를 ${place} 복사했습니다.`;
    // 이름이 겹쳐 건너뛴 항목은 원래 자리에 남아 있으므로 모음에도 남긴다.
    const left = (await client.request<(FileEntry | null)[]>("entries", locations)).map(Boolean);
    const rest = left.filter(Boolean).length;
    await discard(locations.filter((_, index) => !left[index]));
    return rest ? `${count}개를 ${place} 옮겼습니다. 옮기지 않은 ${rest}개는 모음에 남겼습니다.` : `${count}개를 ${place} 옮기고 모음을 비웠습니다.`;
  });
  // 담은 항목을 활성 탐색창의 폴더에 압축 파일 하나로 만든다.
  const zip = () => run("압축하는 중", async () => {
    const taken = (await client.request<FileEntry[]>("list", target!.location)).map((entry) => entry.name);
    const name = uniqueName(`모음_${localDay().replaceAll("-", "")}.zip`, taken);
    await client.request("operation", { action: "zip", entries: locations, destination: target!.location, name });
    onChanged();
    return `‘${name}’을(를) 만들었습니다.`;
  });

  return (
    <Modal
      title="모음"
      subtitle={items.length ? "여러 폴더에서 담은 항목을 한 번에 보내거나 한 폴더로 모읍니다. 원본은 그대로 있습니다." : "여러 폴더의 파일을 담아 두었다가 한 번에 처리합니다."}
      onClose={() => { if (!busy) onClose(); }}
      wide
      className="basket-dialog"
    >
      {!items.length ? (
        <div className="modal-content basket-empty">
          <PackageOpen size={40} />
          <strong>담긴 항목이 없습니다</strong>
          <p>탐색창이나 검색 결과에서 항목을 고르고 <kbd>{/Mac/.test(navigator.platform) ? "⌘B" : "Ctrl+B"}</kbd> 또는 오른쪽 단추 메뉴의 ‘모음에 담기’를 누르세요.</p>
        </div>
      ) : (
        <>
          <ul className="picked-files" aria-label="모음에 담은 항목">
            {items.map((item) => {
              const entry = found?.get(key(item));
              const root = roots.find((candidate) => candidate.id === item.rootId);
              const remove = <button className="icon-button" aria-label={`${item.name} 모음에서 빼기`} title="모음에서 빼기" disabled={!!busy} onClick={() => void discard([item])}><X size={14} /></button>;
              return entry ? (
                <FileRow key={key(item)} entry={entry} root={root}>
                  {entry.kind === "file" && <button className="icon-button" aria-label={`${item.name} 미리보기`} title="미리보기" onClick={() => onPreview(entry)}><Eye size={14} /></button>}
                  <button className="icon-button" aria-label={`${item.name} 위치 열기`} title="탐색창에서 위치 열기" onClick={() => { onClose(); onReveal(entry); }}><FolderOpen size={14} /></button>
                  {remove}
                </FileRow>
              ) : (
                <li key={key(item)} className={`picked-file ${found ? "missing" : ""}`}>
                  <span className="file-icon"><FileQuestion size={17} /></span>
                  <span className="picked-name">
                    <strong>{item.name}</strong>
                    <small>{found ? `찾을 수 없음 · ${locationLabel(root, item.path)}` : "확인하는 중…"}</small>
                  </span>
                  <span className="picked-buttons">{remove}</span>
                </li>
              );
            })}
          </ul>
          <div className="basket-summary">
            <span role="status">
              {busy ? <><LoaderCircle className="spin" size={13} /> {busy}…</> : `${items.length}개${folders ? ` (폴더 ${folders}개)` : ""} · 파일 ${formatSize(bytes)}`}
            </span>
            {missing.length > 0 && <button className="text-button" onClick={() => void discard(missing)}>찾을 수 없는 {missing.length}개 빼기</button>}
            <button className="text-button" disabled={!!busy} onClick={() => void discard()}>모음 비우기</button>
          </div>
          {error && <p className="error-text" role="alert">{error}</p>}
          <footer className="modal-footer basket-actions">
            <div role="group" aria-label="보내기">
              <strong>보내기</strong>
              <button className="button primary" disabled={blocked} title="ZIP 하나로 묶어 클립보드에 넣습니다. 메일·메신저 창에 붙여넣으세요." onClick={() => void run("압축하는 중", async () => `‘${await zipToClipboard(locations)}’을(를) 복사했습니다. 메일·메신저 창에 붙여넣어 보내세요.`)}><Mail size={14} />압축해서 복사</button>
              <button className="button secondary" disabled={blocked} title="파일 그대로 클립보드에 넣습니다" onClick={() => void run("복사하는 중", async () => { await copyFiles(locations); return `${locations.length}개를 복사했습니다. 원하는 곳에 붙여넣으세요.`; })}><Copy size={14} />파일 복사</button>
              <button className="button secondary" disabled={blocked} title="전체 경로를 한 줄에 하나씩 복사합니다" onClick={() => void run("복사하는 중", async () => { await writeClipboard(entries.map((entry) => locationPath(roots.find((root) => root.id === entry.rootId), entry.path)).join("\n")); return `경로 ${entries.length}개를 복사했습니다.`; })}><ClipboardCopy size={14} />경로 복사</button>
              <button className="button secondary" disabled={blocked} title="이름·경로·크기·날짜를 엑셀에서 여는 표로 저장합니다" onClick={() => void run("저장하는 중", async () => (await exportEntries(entries, roots) ? `목록 ${entries.length}개를 저장했습니다.` : undefined))}><Download size={14} />목록 저장…</button>
            </div>
            <div role="group" aria-label="활성 탐색창 폴더로 모으기">
              <strong title={target?.label}>{target ? `‘${target.label.split("/").pop()}’ 폴더로` : "열린 폴더 없음"}</strong>
              <button className="button secondary" disabled={blocked || !target} onClick={() => void transfer("copy")}><Copy size={14} />복사</button>
              <button className="button secondary" disabled={blocked || !target} onClick={() => void transfer("move")}><FolderInput size={14} />이동</button>
              <button className="button secondary" disabled={blocked || !target} onClick={() => void zip()}><FileArchive size={14} />ZIP 만들기</button>
            </div>
          </footer>
        </>
      )}
    </Modal>
  );
}
