import { useEffect, useMemo, useState } from "react";
import { Folder } from "lucide-react";
import type { IndexClient } from "../client";
import { folderRows, parseFolders } from "../folderList";
import type { FileEntry, Location } from "../types";

// 엑셀·메모에서 붙여넣은 목록을 미리 보여 주고 폴더를 한 번에 만든다.
export function FolderListForm({ client, location, busy, onCreate }: { client: IndexClient; location: Location; busy: boolean; onCreate: (folders: string[]) => void }) {
  const [text, setText] = useState("");
  const [taken, setTaken] = useState<string[]>([]);
  const same = (name: string) => name.normalize("NFC").toLowerCase();
  useEffect(() => {
    let alive = true;
    client.request<FileEntry[]>("list", location).then(
      (list) => { if (alive) setTaken(list.filter((entry) => entry.kind === "directory").map((entry) => same(entry.name))); },
      () => undefined,
    );
    return () => { alive = false; };
  }, [client, location.rootId, location.path]);
  const plan = useMemo(() => parseFolders(text), [text]);
  const rows = useMemo(() => folderRows(plan.folders), [plan]);
  const exists = (row: { name: string; depth: number }) => row.depth === 0 && taken.includes(same(row.name));
  const count = rows.filter((row) => !exists(row)).length;
  return (
    <form className="folder-list-form" onSubmit={(event) => { event.preventDefault(); if (count && !plan.errors.length && !busy) onCreate(plan.folders); }}>
      <textarea
        data-autofocus
        aria-label="만들 폴더 목록"
        rows={7}
        spellCheck={false}
        placeholder={"엑셀에서 복사한 칸이나 메모를 붙여넣으세요.\n\n01_기획\n01_기획/회의록\n02_설계"}
        value={text}
        onChange={(event) => setText(event.target.value)}
      />
      <p>한 줄이 폴더 하나입니다. 엑셀의 오른쪽 칸과 ‘/’ 뒤는 하위 폴더가 되고, 비어 있는 앞 칸은 윗줄과 같은 폴더로 봅니다.</p>
      {plan.errors.length > 0 && (
        <ul className="error-text" role="alert">
          {plan.errors.slice(0, 5).map((error) => <li key={error.line}>{error.line}번째 줄: {error.message}</li>)}
          {plan.errors.length > 5 && <li>그 밖에 고칠 줄 {plan.errors.length - 5}개</li>}
        </ul>
      )}
      {rows.length > 0 && (
        <ul className="folder-preview" aria-label="만들어질 폴더">
          {rows.slice(0, 300).map((row) => (
            <li key={row.path} style={{ paddingLeft: 10 + row.depth * 18 }}>
              <Folder size={14} /><span>{row.name}</span>{exists(row) && <small>이미 있음</small>}
            </li>
          ))}
          {rows.length > 300 && <li>… 모두 {rows.length.toLocaleString()}개</li>}
        </ul>
      )}
      <button className="button primary full-width" disabled={busy || !count || plan.errors.length > 0}>
        {busy ? "만드는 중" : count ? `폴더 ${count.toLocaleString()}개 만들기` : "폴더 만들기"}
      </button>
    </form>
  );
}
