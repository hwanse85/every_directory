import { useEffect, useState } from "react";
import { Eye, ExternalLink, FolderOpen, LoaderCircle } from "lucide-react";
import type { IndexClient } from "../client";
import type { ConnectedRoot, FileEntry, VersionList } from "../types";
import { FileRow, modifiedText } from "./FileRow";
import { Modal } from "./Modal";

// 이름만 조금씩 다른 같은 문서를 최신순으로 모아 보여 주고, 고른 파일보다 새 버전이 있으면 알려 준다.
// 이름의 날짜나 차수만 다르면 날마다 새로 쓴 문서일 수도 있어 ‘버전’이라고 단정하지 않는다.
export function Versions({ client, entry, roots, onOpen, onPreview, onReveal, onClose }: {
  client: IndexClient;
  entry: FileEntry;
  roots: ConnectedRoot[];
  onOpen: (entry: FileEntry) => void;
  onPreview: (entry: FileEntry) => void;
  onReveal: (entry: FileEntry) => void;
  onClose: () => void;
}) {
  const [found, setFound] = useState<VersionList>();
  const [error, setError] = useState("");
  const [folderOnly, setFolderOnly] = useState(false);
  useEffect(() => {
    let alive = true;
    client.request<VersionList>("versions", { rootId: entry.rootId, path: entry.path }).then(
      (value) => { if (alive) setFound(value); },
      (cause) => { if (alive) setError(cause instanceof Error ? cause.message : String(cause)); },
    );
    return () => { alive = false; };
  }, [client, entry.rootId, entry.path]);
  const newest = found?.entries[0];
  const newer = found?.newer ?? 0;
  const nearby = (item: FileEntry) => !folderOnly || (item.rootId === entry.rootId && item.parent === entry.parent);
  const similar = found?.similar.filter(nearby) ?? [];
  // 묶인 파일보다 더 최근에 고친 비슷한 파일 수. 진짜 최신본이 그쪽에 있을 수 있다.
  const later = found?.similar.filter((item) => (item.modified ?? 0) > (newest?.modified ?? 0)).length ?? 0;
  // 파일 하나와 미리보기·열기·위치 열기 단추
  const row = (item: FileEntry) => (
    <FileRow
      key={item.id}
      entry={item}
      root={roots.find((root) => root.id === item.rootId)}
      marks={<>{item.id === newest?.id && <em className="mark-newest">{found?.dated ? "가장 최근" : "최신"}</em>}{item.id === entry.id && <em>고른 파일</em>}</>}
    >
      {item.kind === "file" && <button className="icon-button" aria-label={`${item.name} 미리보기`} title="미리보기" onClick={() => onPreview(item)}><Eye size={14} /></button>}
      <button className="icon-button" aria-label={`${item.name} 열기`} title="기본 앱으로 열기" onClick={() => onOpen(item)}><ExternalLink size={14} /></button>
      <button className="icon-button" aria-label={`${item.name} 위치 열기`} title="탐색창에서 위치 열기" onClick={() => { onClose(); onReveal(item); }}><FolderOpen size={14} /></button>
    </FileRow>
  );
  return (
    <Modal title="버전 모아 보기" subtitle={found ? `‘${found.title}’ ${found.total.toLocaleString()}개 · 수정한 날짜가 최근인 순서` : entry.name} onClose={onClose} wide className="versions-dialog">
      {error ? <p className="modal-content error-text" role="alert">{error}</p> : !found || !newest ? (
        <p className="modal-content" role="status"><LoaderCircle className="spin" size={15} /> 같은 문서를 찾고 있습니다…</p>
      ) : (
        <>
          <div className={`versions-notice ${newer + later > 0 ? "newer" : ""}`} role="status">
            <span>
              {newer > 0
                ? <>고른 파일보다 최근에 고친 {found.dated ? "파일" : "버전"}이 <strong>{newer}개</strong> 있습니다. 가장 {found.dated ? "최근 것은" : "최신은"} ‘{newest.name}’({modifiedText(newest)})입니다.{found.dated && " 이름의 날짜나 차수가 다르니, 날마다 새로 쓰는 문서라면 다른 문서일 수 있습니다."}</>
                : found.total === 1 ? "다른 버전을 찾지 못했습니다." : later > 0 ? "버전으로 묶은 파일 가운데 고른 파일이 가장 최신입니다." : "고른 파일이 가장 최신입니다."}
              {later > 0
                ? <> 이름이 비슷한 다른 파일 가운데 <strong>{later}개</strong>는 {newer > 0 ? "그보다도" : "고른 파일보다"} 더 최근에 고쳤으니, 같은 문서인지 확인해 주세요.</>
                : found.similar.length > 0 && " 이름이 비슷한 다른 파일도 아래에 있으니 같은 문서인지 확인해 주세요."}
            </span>
            {newer > 0 && <button className="button primary small" onClick={() => onOpen(newest)}><ExternalLink size={13} />{found.dated ? "가장 최근 파일 열기" : "최신 버전 열기"}</button>}
          </div>
          <div className="versions-lists">
            <ul className="picked-files" aria-label="같은 문서의 버전">{found.entries.filter(nearby).map(row)}</ul>
            {similar.length > 0 && <>
              <h3 id="versions-similar">이름이 비슷한 다른 파일 <small>날짜나 차수, 이름 뒤에 붙은 말이 다릅니다 · 최대 10개</small></h3>
              <ul className="picked-files" aria-labelledby="versions-similar">{similar.map(row)}</ul>
            </>}
          </div>
          <div className="basket-summary">
            <label><input type="checkbox" checked={folderOnly} onChange={(event) => setFolderOnly(event.target.checked)} />고른 파일이 있는 폴더만</label>
            <span>{found.total > found.entries.length ? `최근 ${found.entries.length}개만 표시` : "연결한 폴더 전체에서 찾았습니다. 버전 숫자·날짜·‘최종’ 같은 표시를 뺀 이름이 같으면 같은 문서로 봅니다."}</span>
          </div>
        </>
      )}
    </Modal>
  );
}
