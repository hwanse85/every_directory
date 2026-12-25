import assert from "node:assert/strict";
import { readdirSync, readFileSync } from "node:fs";
import path from "node:path";
import test from "node:test";

const help = readFileSync("src/help/help.html", "utf8");
// HTML 조각에서 태그와 기호 표기를 걷어낸 글자만 남긴다.
const plain = (html: string) => html.replace(/<[^>]+>/g, "").replaceAll("&lt;", "<").replaceAll("&gt;", ">").replaceAll("&nbsp;", " ").replaceAll("&amp;", "&").trim();
// 화면을 만드는 소스 전체
function source(folder: string): string {
  return readdirSync(folder, { withFileTypes: true })
    .map((item) => (item.isDirectory() ? source(path.join(folder, item.name)) : /\.tsx?$/.test(item.name) ? readFileSync(path.join(folder, item.name), "utf8") : ""))
    .join("\n");
}

test("도움말의 절과 안쪽 링크가 서로 맞는다", () => {
  const ids = [...help.matchAll(/ id="([^"]+)"/g)].map(([, id]) => id);
  assert.equal(new Set(ids).size, ids.length, "겹친 id가 있습니다");
  for (const [, id] of help.matchAll(/href="#([^"]+)"/g)) assert.ok(ids.includes(id), `없는 절로 가는 링크: ${id}`);
  // 목차는 모든 절을 읽어야 한다. HelpCenter.tsx가 같은 모양으로 읽는다.
  const sections = [...help.matchAll(/<section /g)].length;
  assert.equal([...help.matchAll(/<section id="[^"]+" data-title="[^"]+"(?: data-group="[^"]+")?>/g)].length, sections);
});

test("도움말에 적은 단추와 메뉴 이름이 화면에 실제로 있다", () => {
  const screen = source("src") + readFileSync("src-tauri/src/desktop.rs", "utf8");
  const missing = [...new Set([...help.matchAll(/<em>(.*?)<\/em>/gs)].map(([, name]) => plain(name)))].filter((name) => !screen.includes(name.replaceAll("\\", "\\\\")) && !screen.includes(name));
  assert.deepEqual(missing, []);
});

test("README의 한국어판과 영어판이 같은 기능을 소개한다", () => {
  const korean = readFileSync("README.md", "utf8"), english = readFileSync("README.en.md", "utf8");
  for (const [name, translated] of [
    ["초성", "initial consonants"], ["문서 번호", "document numbers"], ["본문에서 찾고", "Searches the text"], ["최근 문서", "Recent documents"], ["`Space`로", "`Space` previews"],
    ["일괄 이름 변경", "batch rename"], ["여러 폴더 한꺼번에", "many folders at once"], ["캡처한 그림과 복사한 글", "screenshot or copied text"], ["다른 앱으로 열기", "open with another app"], ["작업 공간", "saved workspaces"], ["터미널", "terminal"],
    ["되돌리고 다시 실행", "can be redone"], ["둘 다 보관", "keep both"], ["모음에 담아", "in a basket"], ["경로 복사", "Copy paths"], ["파일 목록 내보내기", "export a file list"], ["UU 인코딩", "UU encoding"], ["다음 버전 이름", "next version name"],
    ["빠른 검색 창", "quick search window"], ["클립보드 이력", "clipboard history"], ["탐색기의 오른쪽 단추 메뉴", "Explorer context menu"], ["설정 옮기기", "settings transfer"], ["부서 기본 설정", "department defaults"], ["포터블 판", "portable edition"], ["`F10`", "`F10`"],
  ]) {
    assert.ok(korean.includes(name), `README.md에 없는 기능: ${name}`);
    assert.ok(english.includes(translated), `README.en.md에 없는 기능: ${translated}`);
  }
});

test("새 기능이 도움말에 빠짐없이 있다", () => {
  const text = plain(help);
  for (const name of [
    "지금 보는 폴더에서만 찾기", "본문 찾기 켜기", "최근 문서", "문서 번호", "문서 미리보기", "지금 편집 중", "빠른 검색 창",
    "실행 취소", "다시 실행", "둘 다 보관", "일괄 이름 변경", "목록으로", "여러 폴더 만들기", "캡처한 그림",
    "모음", "압축해서 복사", "버전 모아 보기", "이름이 비슷한 다른 파일", "새 버전으로 복제", "네트워크 경로", "다른 앱으로 열기", "이 작업 건너뛰기", "파일 목록 내보내기", "UU 인코딩", "작업 공간",
    "Windows 메뉴 더 보기", "설정 옮기기", "부서 기본 설정", "클립보드 이력", "이 PC",
  ]) assert.ok(text.includes(name), `도움말에 없는 기능: ${name}`);
});
