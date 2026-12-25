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

test("새 기능이 도움말에 빠짐없이 있다", () => {
  const text = plain(help);
  for (const name of [
    "지금 보는 폴더에서만 찾기", "본문 찾기 켜기", "최근 문서", "문서 번호", "문서 미리보기", "지금 편집 중", "빠른 검색 창",
    "실행 취소", "다시 실행", "둘 다 보관", "일괄 이름 변경", "목록으로", "여러 폴더 만들기", "캡처한 그림",
    "모음", "압축해서 복사", "버전 모아 보기", "새 버전으로 복제", "네트워크 경로", "다른 앱으로 열기",
    "Windows 메뉴 더 보기", "설정 옮기기", "부서 기본 설정", "클립보드 이력", "이 PC",
  ]) assert.ok(text.includes(name), `도움말에 없는 기능: ${name}`);
});
