import assert from "node:assert/strict";
import test from "node:test";
import { cleanSettings, collectSettings, defaultSettings, describeSettings, findLocation, folderNote, mergeSearches, pickSettings, type Settings } from "../src/settingsFile";
import type { SavedSearch } from "../src/types";

const root = { id: "a", name: "업무", absolutePath: "\\\\?\\UNC\\server\\업무", count: 0, skipped: 0, lastIndexed: 0 };
const place = { id: "pc:C", name: "C:", absolutePath: "C:\\", count: 0, skipped: 0, lastIndexed: 0 };
const search: SavedSearch = { id: "1", name: "이번 달 보고", query: "보고", mode: "normal", category: "document", scope: "", within: { rootId: "a", path: "보고/2026" }, fullPath: false, caseSensitive: false, period: "month" };
const copy = () => structuredClone(defaultSettings) as Settings;

test("an exported file holds changed settings and paths instead of folder ids", () => {
  const current = copy();
  current.preferences.fontScale = 120;
  current.desktop.startInTray = true;
  current.screen.theme = "dark";
  const file = collectSettings(current, [root], [place], [search, { ...search, id: "2", name: "전체", within: undefined, scope: "a" }], [{ rootId: "a", path: "양식" }, { rootId: "pc:C", path: "자료" }, { rootId: "없음", path: "x" }]);
  assert.deepEqual(file.folders, ["\\\\server\\업무"]);
  assert.deepEqual([file.preferences, file.desktop, file.screen], [{ fontScale: 120 }, { startInTray: true }, { theme: "dark" }]);
  assert.deepEqual(file.savedSearches.map((item) => item.folder), ["\\\\server\\업무\\보고\\2026", "\\\\server\\업무"]);
  assert.ok(!("scope" in file.savedSearches[0]) && !("id" in file.savedSearches[0]) && !("within" in file.savedSearches[0]));
  assert.deepEqual(file.favorites, ["\\\\server\\업무\\양식", "C:\\자료"]);
});

test("the preview shows only what would change, in words", () => {
  const current = copy();
  current.screen.theme = "dark";
  const file = cleanSettings({
    folders: ["/a/공유", "/b/꺼진 서버", 3],
    preferences: { fontScale: 9999, contentSearch: true, showHidden: "예", 없는설정: 1, userActions: [{ name: "편집기로 열기", program: "/usr/bin/edit", args: ["{path}"] }] },
    desktop: { keepRunning: true, defaultSearchMode: "fuzzy" },
    screen: { theme: "light", density: "comfortable", searchSort: { key: "size", descending: true } },
    savedSearches: [{ ...search, folder: "/a/공유/보고" }, { name: "검색어 없는 줄" }, null],
    favorites: "문자열",
  }, current);
  const sections = describeSettings(file, current, [{ label: "공유", path: "/a/공유", found: true, connected: true, estimate: 3 }, { label: "꺼진 서버", path: "/b/꺼진 서버", found: false, connected: false, estimate: null }]);
  assert.deepEqual(sections.map((section) => [section.title, section.items.map((item) => `${item.label} | ${item.detail}${item.disabled ? " | 못 고름" : ""}`)]), [
    ["연결할 폴더", ["공유 | /a/공유 · 연결됨 | 못 고름", "꺼진 서버 | /b/꺼진 서버 · 지금 열 수 없음 | 못 고름"]],
    ["프로그램 설정", ["파일 목록 글자 크기 | 100% → 140%", "빠른 검색 사용자 동작 | 편집기로 열기: /usr/bin/edit {path}", "본문 검색(content:) | 끔 → 켬", "기본 검색 방식 | 초성 + 일반 → 퍼지"]],
    ["화면 구성", ["화면 테마 | 다크 → 라이트", "검색 결과 정렬 | 바뀜"]],
    ["저장한 검색", ["이번 달 보고 | 보고 · 보고 폴더"]],
  ]);
});

test("only the picked items are kept", () => {
  const file = cleanSettings({ folders: ["/a", "/b"], preferences: { fontScale: 120, contentSearch: true }, screen: { theme: "dark" }, savedSearches: [search], favorites: ["/a/x"] }, copy());
  const picked = pickSettings(file, new Set(["folders//b", "preferences/contentSearch", "savedSearches/이번 달 보고"]));
  assert.deepEqual([picked.folders, picked.preferences, picked.desktop, picked.screen, picked.savedSearches.length, picked.favorites], [["/b"], { contentSearch: true }, {}, {}, 1, []]);
});

test("imported searches replace the same name and keep their folder path", () => {
  const { id: _id, scope: _scope, within: _within, ...shared } = search;
  const merged = mergeSearches([search, { ...search, id: "2", name: "남김" }], [{ ...shared, query: "새 검색어", folder: "\\\\server\\업무\\보고" }]);
  assert.deepEqual(merged.map((item) => [item.name, item.query, item.folder]), [["남김", "보고", undefined], ["이번 달 보고", "새 검색어", "\\\\server\\업무\\보고"]]);
  assert.deepEqual(findLocation(merged[1].folder!, [root]), { rootId: "a", path: "보고" });
  assert.equal(findLocation("\\\\다른 서버\\폴더", [root]), undefined);
});

test("folder notes explain how long connecting takes", () => {
  const folder = { label: "", path: "", found: true, connected: false, estimate: 1200 };
  assert.equal(folderNote(folder), "상위 항목 약 1,200개 · 수 초");
  assert.equal(folderNote({ ...folder, estimate: null }), "연결할 수 있음");
  assert.equal(folderNote({ ...folder, estimate: 50000 }), "항목이 많아 수 분 걸릴 수 있음");
});
