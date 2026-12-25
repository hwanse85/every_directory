import { DocumentView } from "./DocumentView";
import { formatSize } from "./FileIcon";
import type { FileEntry } from "../types";

// 빠른 검색에서 고른 파일의 내용(글·표·이미지·PDF)을 창을 열지 않고 보여 준다.
export function QuickPreview({ entry }: { entry: FileEntry }) {
  return (
    <div className="quick-preview" aria-label={`${entry.name} 미리보기`}>
      <div className="quick-preview-meta">
        <strong title={entry.name}>{entry.name}</strong>
        <span>{entry.kind === "directory" ? "폴더" : `${entry.extension.toUpperCase()} · ${formatSize(entry.size)}`}</span>
      </div>
      <div className="quick-preview-body" tabIndex={-1}><DocumentView entry={entry} /></div>
    </div>
  );
}
