import assert from "node:assert/strict";
import { readdirSync, readFileSync } from "node:fs";
import path from "node:path";
import test from "node:test";
import ts from "typescript";

// 마우스 동작만 있고 스스로 키를 받지 않는 요소와, 같은 일을 하는 키보드 방법.
// 새 항목이 생기면 시험이 실패한다. 키보드로 하는 방법을 먼저 만들고 여기에 적는다.
const alternatives: Record<string, string> = {
  "ClipboardHistory <button> onDoubleClick": "‘클립보드로 복사’ 단추",
  "Explorer <div> onContextMenu": "탭은 Shift+F10, 빈 곳은 ‘추가 파일 도구’ 단추",
  "Explorer <div> onDoubleClick": "Ctrl/⌘+L로 주소 입력",
  "Explorer <input> onContextMenu": "‘탭 색상 해제’ 단추",
  "FileTable <div> onContextMenu": "‘칼럼 너비 설정’ 단추",
  "FolderTree <button> onAuxClick": "Ctrl/⌘+Enter로 새 탭",
  "HelpCenter <div> onClick": "문서 안 링크에 초점을 두고 Enter",
  "Modal <dialog> onClick": "Esc로 닫기",
  "QuickSearch <div> onClick": "↑↓로 고르기",
  "QuickSearch <div> onDoubleClick": "Enter로 열기",
  "QuickToolbar <div> onContextMenu": "‘도구 막대 편집’ 단추",
};
const mouse = ["onClick", "onDoubleClick", "onContextMenu", "onAuxClick"];
// 초점을 받고 Enter·Space로 눌리는 요소
const pressable = ["button", "a", "input", "select", "textarea", "label", "summary"];

// 화면 소스에서 마우스로만 되는 요소를 찾는다.
function mouseOnly(): string[] {
  const found = new Set<string>();
  for (const name of readdirSync("src", { recursive: true }) as string[]) {
    if (!name.endsWith(".tsx")) continue;
    const source = ts.createSourceFile(name, readFileSync(path.join("src", name), "utf8"), ts.ScriptTarget.Latest, true, ts.ScriptKind.TSX);
    const visit = (node: ts.Node) => {
      if (ts.isJsxOpeningElement(node) || ts.isJsxSelfClosingElement(node)) {
        const tag = node.tagName.getText();
        const attributes = new Map(node.attributes.properties.filter(ts.isJsxAttribute).map((item) => [item.name.getText(), item.initializer?.getText() ?? ""]));
        const keyboard = attributes.has("onKeyDown") && (attributes.has("tabIndex") || pressable.includes(tag));
        for (const event of mouse) {
          // 다른 요소로 번지는 것만 막는 처리는 기능이 아니다.
          const blocks = /^\{\s*\(?\w+\)?\s*=>\s*\w+\.(stopPropagation|preventDefault)\(\)\s*\}$/.test(attributes.get(event) ?? "");
          if (/^[a-z]/.test(tag) && attributes.has(event) && !blocks && !keyboard && !(event === "onClick" && pressable.includes(tag)))
            found.add(`${path.basename(name, ".tsx")} <${tag}> ${event}`);
        }
      }
      ts.forEachChild(node, visit);
    };
    visit(source);
  }
  return [...found].sort();
}

test("마우스로 하는 일은 모두 키보드로도 할 수 있다", () => {
  assert.deepEqual(mouseOnly(), Object.keys(alternatives).sort());
});
