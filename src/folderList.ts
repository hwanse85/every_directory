import { validateName } from "./rename";

// 한 번에 만들 수 있는 폴더 줄 수(엔진의 제한과 같다)
const LIMIT = 1000;

// 붙여넣은 목록에서 읽은 만들 폴더와 고쳐야 할 줄
export interface FolderPlan {
  // ‘상위/하위’ 꼴. 적은 순서를 지키고 겹치는 줄은 한 번만 둔다.
  folders: string[];
  errors: { line: number; message: string }[];
}
// 미리보기에 보여 줄 한 줄. 적지 않았지만 함께 만들어지는 상위 폴더도 들어 있다.
export interface FolderRow { path: string; name: string; depth: number }

// 대소문자와 한글 조합 방식만 다른 이름은 같은 이름으로 본다.
const same = (name: string) => name.normalize("NFC").toLowerCase();

// 엑셀이나 메모에서 붙여넣은 글을 만들 폴더 목록으로 바꾼다. 한 줄이 폴더 하나다.
// 탭으로 나뉜 칸과 ‘/’·‘\’는 하위 폴더이고, 비어 있는 앞쪽 칸은 윗줄 값을 이어받는다(엑셀의 병합된 셀).
export function parseFolders(text: string): FolderPlan {
  const folders = new Map<string, string>();
  const errors: FolderPlan["errors"] = [];
  let above: string[] = [];
  text.split(/\r\n|\r|\n/).forEach((source, index) => {
    if (!source.trim()) return;
    const cells = source.split("\t").map((cell) => cell.trim());
    while (cells.length && !cells.at(-1)) cells.pop();
    try {
      let inherits = true;
      const filled = cells.map((cell, column) => {
        const value = cell || (inherits ? above[column] : undefined);
        if (!value) throw new Error("앞쪽 칸이 비어 있어 어느 폴더 아래인지 알 수 없습니다.");
        inherits = inherits && value === above[column];
        return value;
      });
      const parts = filled.flatMap((cell) => cell.split(/[/\\]/)).map((part) => part.trim()).filter(Boolean);
      if (!parts.length) throw new Error("폴더 이름이 없습니다.");
      parts.forEach(validateName);
      above = filled;
      const path = parts.join("/");
      if (!folders.has(same(path))) folders.set(same(path), path);
    } catch (cause) {
      errors.push({ line: index + 1, message: cause instanceof Error ? cause.message : String(cause) });
    }
  });
  if (folders.size > LIMIT) errors.push({ line: LIMIT + 1, message: `폴더는 한 번에 ${LIMIT.toLocaleString()}개까지 만들 수 있습니다.` });
  return { folders: [...folders.values()], errors };
}

// 만들어질 폴더를 상위·하위 순서로 펼친다.
export function folderRows(folders: string[]): FolderRow[] {
  type Node = { name: string; children: Map<string, Node> };
  const root: Node = { name: "", children: new Map() };
  for (const folder of folders) {
    let node = root;
    for (const name of folder.split("/")) {
      if (!node.children.has(same(name))) node.children.set(same(name), { name, children: new Map() });
      node = node.children.get(same(name))!;
    }
  }
  const rows: FolderRow[] = [];
  const visit = (node: Node, path: string, depth: number) => {
    for (const child of node.children.values()) {
      const next = path ? `${path}/${child.name}` : child.name;
      rows.push({ path: next, name: child.name, depth });
      visit(child, next, depth + 1);
    }
  };
  visit(root, "", 0);
  return rows;
}
