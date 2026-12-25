import test from "node:test";
import assert from "node:assert/strict";
import {
  isComposingKey,
  quickSearchMode,
  shortcutLabel,
  normalizeSearchInput,
  isClipboardKeyword,
} from "../src/quickSearch";

// 업무 문서의 한글 초성과 와일드카드를 자동 구분한다.
test("quick search recognizes Korean initials and filename patterns", () => {
  assert.equal(quickSearchMode("ㅇㅁ ㅂㄱㅅ"), "initials");
  assert.equal(quickSearchMode("보고서"), "initials");
  assert.equal(quickSearchMode("*.pdf"), "initials");
  assert.equal(quickSearchMode("invoice-??.xlsx", "normal"), "wildcard");
});

// 조합 시작과 확정 직전의 브라우저별 입력 이벤트를 보호한다.
test("IME confirmation never triggers a file action", () => {
  assert.equal(isComposingKey({ isComposing: true }, false), true);
  assert.equal(isComposingKey({ keyCode: 229 }, false), true);
  assert.equal(isComposingKey({}, true), true);
  assert.equal(
    isComposingKey({ isComposing: false, keyCode: 13 }, false),
    false,
  );
});

// 같은 기본 설정을 운영체제에 맞는 키 이름으로 안내한다.
test("shortcut labels use macOS and Windows modifiers", () => {
  assert.equal(
    shortcutLabel("CommandOrControl+Shift+Space", true),
    "⌘+⇧+Space",
  );
  assert.equal(
    shortcutLabel("CommandOrControl+Shift+Space", false),
    "Ctrl+Shift+Space",
  );
});

// 연속 자음의 겹받침만 풀고 정상적인 한글·정규식 입력은 보존한다.
test("IME consonant clusters display as separate initials", () => {
  assert.equal(normalizeSearchInput("ᄋᄆ ᄇᄀᄉ", "initials"), "ㅇㅁ ㅂㄱㅅ");
  assert.equal(normalizeSearchInput("ﾷﾱ ﾲﾡﾵ", "initials"), "ㅇㅁ ㅂㄱㅅ");
  assert.equal(normalizeSearchInput("업무 보고서".normalize("NFD"), "initials"), "업무 보고서");
  assert.equal(normalizeSearchInput("ᄇᄀᄉ", "regex"), "ᄇᄀᄉ");
  assert.equal(normalizeSearchInput("ㅂㄳ", "initials"), "ㅂㄱㅅ");
  assert.equal(normalizeSearchInput("ㄺㅄ ㄲㅆ", "initials"), "ㄹㄱㅂㅅ ㄲㅆ");
  assert.equal(
    normalizeSearchInput("업무 보고서 값", "initials"),
    "업무 보고서 값",
  );
  assert.equal(normalizeSearchInput("ㅂㄳ", "regex"), "ㅂㄳ");
});

test("quick search resolves absolute, root-name and relative paths inside connected folders", async () => {
  const { isPathQuery, pathCandidates, pathSearchText, pathQueryMode } = await import("../src/quickSearch");
  const roots = [
    { id: "w", name: "업무 자료", absolutePath: "C:\\Data\\업무 자료", count: 1, lastIndexed: 0, skipped: 0 },
    { id: "m", name: "Projects", absolutePath: "/Users/me/Projects", count: 1, lastIndexed: 0, skipped: 0 },
  ];
  assert.equal(isPathQuery("보고서"), false);
  assert.equal(isPathQuery("프로젝트\\보고서"), true);
  assert.equal(isPathQuery("/Users/me"), true);
  // 정규식의 \는 경로가 아니고, 초성 경로는 초성으로·나머지는 일반 검색으로 찾는다.
  assert.equal(pathQueryMode("\\d{4}", "regex"), undefined);
  assert.equal(pathQueryMode("ㅇㅁ/ㅂㄱㅅ", "initials"), "initials");
  assert.equal(pathQueryMode("ㅇㅁ/ㅂㄱㅅ", "normal"), "initials");
  assert.equal(pathQueryMode("업무/보고서", "wildcard"), "normal");
  assert.equal(pathQueryMode("업무/*.xlsx", "fuzzy"), "normal");
  assert.equal(pathQueryMode("보고서", "normal"), undefined);
  assert.deepEqual(pathCandidates("C:\\Data\\업무 자료\\프로젝트\\", roots), [{ rootId: "w", path: "프로젝트" }]);
  assert.deepEqual(pathCandidates('"c:/data/업무 자료/프로젝트"', roots), [{ rootId: "w", path: "프로젝트" }]);
  assert.deepEqual(pathCandidates("/Users/me/Projects/app/src", roots), [{ rootId: "m", path: "app/src" }]);
  assert.deepEqual(pathCandidates("D:\\Other\\folder", roots), []);
  // 드라이브 문자로 연결한 네트워크 폴더는 드라이브 목록을 알려 주면 찾는다.
  const share = { ...roots[0], id: "s", name: "부서", absolutePath: "\\\\?\\UNC\\nas\\공유\\부서" };
  const drive = { ...roots[0], id: "pc:Z:", name: "Z: 드라이브", absolutePath: "\\\\?\\UNC\\nas\\공유\\" };
  assert.deepEqual(pathCandidates("Z:\\부서\\계약", [share], "", [drive]), [{ rootId: "s", path: "계약" }]);
  assert.equal(pathSearchText("Z:\\부서\\계약", [share], "", [drive]), "계약");
  assert.deepEqual(pathCandidates("업무 자료\\프로젝트", roots)[0], { rootId: "w", path: "프로젝트" });
  assert.deepEqual(pathCandidates("프로젝트/보고서", roots, "w"), [{ rootId: "w", path: "프로젝트/보고서" }]);
  assert.equal(pathSearchText("C:\\Data\\업무 자료\\프로젝트\\보고서", roots), "프로젝트/보고서");
  assert.equal(pathSearchText("업무 자료/프로젝트", roots), "프로젝트");
});

// 설정 키워드와 clip·클립·클립보드 모두 클립보드 이력을 연다.
test("quick search opens the clipboard for clip, 클립 and 클립보드", () => {
  for (const text of ["clip", " CLIP ", "클립", "클립보드", "클립보드".normalize("NFD"), "내키워드"]) assert.equal(isClipboardKeyword(text, "내키워드"), true, text);
  for (const text of ["", "clips", "클립보드 이력", "보드"]) assert.equal(isClipboardKeyword(text, "clip"), false, text);
});
