import { useState } from "react";
import { Download, ExternalLink, FileText } from "lucide-react";
import { DocumentView } from "./DocumentView";
import { Modal } from "./Modal";
import { formatSize } from "./FileIcon";
import { fileUrl, isDesktop, saveFileCopy } from "../client";
import type { ConnectedRoot, FileEntry } from "../types";
import { locationLabel } from "../paths";

// 파일 내용을 큰 창으로 보여 주고, 필요하면 기본 앱으로 열거나 사본을 저장한다.
export function Preview({ entry, root, onOpen, onClose }: {
  entry: FileEntry;
  root: ConnectedRoot;
  onOpen: (entry: FileEntry) => void;
  onClose: () => void;
}) {
  const [error, setError] = useState("");
  return (
    <Modal title={entry.name} subtitle={locationLabel(root, entry.parent)} onClose={onClose} wide className="preview-modal">
      <div className="preview-meta">
        <span>{entry.kind === "directory" ? "폴더" : `${entry.extension.toUpperCase()} 파일`}</span>
        <span>{formatSize(entry.size)}</span>
        {entry.modified && <span>{new Date(entry.modified).toLocaleString("ko-KR")} 수정</span>}
        {error && <span className="error-text" role="alert">{error}</span>}
        {!root.demo && (
          <span className="preview-buttons">
            {isDesktop ? (
              <button className="button secondary small" onClick={() => void saveFileCopy(entry.rootId, entry.path, entry.name).catch((cause: unknown) => setError(String(cause)))}>
                <Download size={14} />사본 저장
              </button>
            ) : (
              <a className="button secondary small" href={fileUrl(entry.rootId, entry.path, true)} download><Download size={14} />다운로드</a>
            )}
            <button className="button primary small" onClick={() => { onClose(); onOpen(entry); }}><ExternalLink size={14} />기본 앱으로 열기</button>
          </span>
        )}
      </div>
      {/* 화살표·Page Down으로 바로 넘겨 볼 수 있게 내용에 초점을 둔다. */}
      <div className={`preview-body ${entry.extension === "pdf" ? "pdf-body" : ""}`} tabIndex={0} data-autofocus aria-label="파일 내용">
        {root.demo ? (
          <div className="preview-empty">
            <FileText size={44} />
            <h3>샘플 파일입니다</h3>
            <p>내 폴더를 연결하면 실제 파일을 미리 볼 수 있습니다.</p>
          </div>
        ) : (
          <DocumentView entry={entry} />
        )}
      </div>
    </Modal>
  );
}
