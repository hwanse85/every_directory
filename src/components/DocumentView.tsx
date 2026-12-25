import { lazy, Suspense, useEffect, useRef, useState } from "react";
import { FileText, LoaderCircle, LockKeyhole, UserPen } from "lucide-react";
import { fileUrl, isDesktop, readDocument } from "../client";
import type { DocumentContent, FileEntry } from "../types";

const PdfPreview = lazy(() => import("./PdfPreview"));
const imageTypes = ["png", "jpg", "jpeg", "webp", "gif", "svg", "avif", "bmp"];
const audioTypes = ["mp3", "wav", "ogg", "m4a", "flac"];
const videoTypes = ["mp4", "webm", "mov"];
const sheetTypes = ["xls", "xlsx", "xlsm", "xlt", "xltx", "csv", "tsv"];
// 글꼴 너비를 맞춰 읽어야 하는 글자 파일이 아닌, 글 위주의 문서
const proseTypes = ["hwp", "hwt", "hwpx", "doc", "dot", "docx", "docm", "dotx", "ppt", "pps", "pptx", "pptm", "ppsx", "rtf"];
// 웹 서버에서 그대로 보여 줄 수 있는 글자 파일
const webTextTypes = ["md", "txt", "csv", "tsv", "json", "log", "xml", "html", "css", "js", "jsx", "ts", "tsx", "py", "rs", "go", "java", "sh", "yml", "yaml", "ini", "toml", "sql"];

// 읽은 문서를 제목·글·표 순서로 그린다. 시트와 슬라이드가 여럿이면 이름을 눌러 바로 옮겨 간다.
function DocumentBody({ content, extension }: { content: DocumentContent; extension: string }) {
  const titles = useRef(new Map<number, HTMLHeadingElement>());
  const [large, setLarge] = useState(false);
  const jumps = content.blocks.flatMap((block, index) => (block.type === "title" ? [{ index, text: block.text }] : []));
  const kind = sheetTypes.includes(extension) ? "sheet" : proseTypes.includes(extension) ? "prose" : "code";
  return (
    <div className={`document-view ${kind} ${large ? "large-page" : ""}`}>
      {content.image && (
        <button className="document-page" aria-pressed={large} title={large ? "작게 보기" : "크게 보기"} onClick={() => setLarge(!large)}>
          <img src={content.image} alt="문서 첫 장 모습" />
        </button>
      )}
      <div className="document-text">
        {jumps.length > 1 && (
          <nav className="document-jumps" aria-label="문서 안에서 옮겨 가기">
            {jumps.map((jump) => (
              <button key={jump.index} onClick={() => titles.current.get(jump.index)?.scrollIntoView({ block: "start" })}>{jump.text}</button>
            ))}
          </nav>
        )}
        {content.blocks.map((block, index) =>
          block.type === "title" ? (
            <h3 key={index} ref={(node) => { if (node) titles.current.set(index, node); else titles.current.delete(index); }}>{block.text}</h3>
          ) : block.type === "text" ? (
            <pre key={index}>{block.text}</pre>
          ) : (
            <div className="document-table" key={index}>
              <table>
                <tbody>
                  {block.rows.map((row, line) => (
                    <tr key={line}>
                      {row.map((cell, column) => <td key={column} className={/^-?[\d,]+(\.\d+)?%?$/.test(cell) ? "number" : undefined}>{cell}</td>)}
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          ),
        )}
        {content.truncated && <p className="document-note">앞부분만 표시했습니다. 전체 내용은 기본 앱으로 열어 확인하세요.</p>}
      </div>
    </div>
  );
}

// 파일 종류에 맞는 미리보기. 탐색기 창과 빠른 검색이 함께 쓴다.
export function DocumentView({ entry }: { entry: FileEntry }) {
  const [content, setContent] = useState<DocumentContent>();
  const [error, setError] = useState("");
  const extension = entry.extension.toLowerCase();
  const url = fileUrl(entry.rootId, entry.path);
  const media = [...imageTypes, ...audioTypes, ...videoTypes].includes(extension);
  const readable = entry.kind === "file" && !media && (isDesktop || webTextTypes.includes(extension));
  useEffect(() => {
    setContent(undefined);
    setError("");
    if (!readable) return;
    let alive = true;
    readDocument(entry).then(
      (value) => { if (alive) setContent(value); },
      (cause: Error) => { if (alive) setError(cause.message); },
    );
    return () => { alive = false; };
    // 이름만 같은 다른 항목으로 바뀌었을 때만 다시 읽는다.
  }, [entry.rootId, entry.path, entry.modified, readable]);

  if (error) return <div className="preview-empty error-text" role="alert">{error}</div>;
  if (imageTypes.includes(extension))
    return <img src={url} alt={entry.name} onError={() => setError("이미지를 읽지 못했습니다. 파일 상태를 확인해 주세요.")} />;
  if (audioTypes.includes(extension)) return <audio src={url} controls />;
  if (videoTypes.includes(extension)) return <video src={url} controls />;
  if (readable && !content) return <div className="preview-empty" role="status"><LoaderCircle className="spin" />파일을 읽고 있습니다</div>;
  const pdf = extension === "pdf" && !content?.notice;
  return (
    <>
      {content?.editor && <p className="document-status" role="note"><UserPen size={14} />지금 편집 중: {content.editor} · 열면 읽기 전용일 수 있습니다.</p>}
      {content?.notice && <p className="document-status locked" role="note"><LockKeyhole size={14} />{content.notice}</p>}
      {pdf ? (
        <Suspense fallback={<p role="status">PDF 미리보기를 준비합니다…</p>}><PdfPreview key={url} url={url} /></Suspense>
      ) : content?.blocks.length || content?.image ? (
        <DocumentBody key={entry.id} content={content} extension={extension} />
      ) : !content?.notice && (
        <div className="preview-empty">
          <FileText size={44} />
          <p>{entry.kind === "directory" ? "폴더는 열어서 내용을 확인하세요." : content ? "글이 없는 빈 문서입니다." : "이 형식은 앱 안에서 볼 수 없습니다. 기본 앱으로 열어 주세요."}</p>
        </div>
      )}
    </>
  );
}
