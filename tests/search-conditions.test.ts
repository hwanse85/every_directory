import test from "node:test";
import assert from "node:assert/strict";
import { normalizePeriod, periodStart, searchableLocation } from "../src/searchConditions";
import { highlightRanges } from "../src/highlight";
import { FileIndex, categoryOf } from "../src/search";
import type { ConnectedRoot, FileEntry } from "../src/types";

const root = (id: string, absolutePath: string, browse = false): ConnectedRoot => ({ id, name: id, absolutePath, count: 0, skipped: 0, lastIndexed: 0, ...(browse ? { browse } : {}) });
// 경로와 수정 시각으로 항목을 만든다.
const file = (path: string, modified = 0): FileEntry => ({ id: `r:${path}`, rootId: "r", path, name: path.split("/").pop()!, parent: path.split("/").slice(0, -1).join("/"), extension: path.split(".").pop()!, kind: "file", modified });

test("periods start at local midnight and count today", () => {
  const now = new Date(2026, 2, 3, 15, 30);
  assert.equal(periodStart("", now), undefined);
  assert.equal(periodStart("today", now), new Date(2026, 2, 3).getTime());
  assert.equal(periodStart("week", now), new Date(2026, 1, 25).getTime());
  assert.equal(periodStart("month", now), new Date(2026, 1, 2).getTime());
  assert.equal(periodStart("year", now), new Date(2026, 0, 1).getTime());
  assert.equal(normalizePeriod("week"), "week");
  assert.equal(normalizePeriod("decade"), "");
});

test("a browsed folder is searched through the connected folder that contains it", () => {
  const roots = [root("업무", "/Users/example/업무"), root("하위", "/Users/example/업무/하위")];
  const places = [root("pc:/", "/", true), root("pc:home", "/Users/example", true)];
  assert.deepEqual(searchableLocation({ rootId: "업무", path: "계약" }, roots, places), { rootId: "업무", path: "계약" });
  assert.deepEqual(searchableLocation({ rootId: "pc:home", path: "업무/계약/변경" }, roots, places), { rootId: "업무", path: "계약/변경" });
  assert.deepEqual(searchableLocation({ rootId: "pc:/", path: "Users/example/업무/하위" }, roots, places), { rootId: "하위", path: "" });
  assert.equal(searchableLocation({ rootId: "pc:home", path: "내려받기" }, roots, places), undefined);
  assert.equal(searchableLocation({ rootId: "없음", path: "" }, roots, places), undefined);
});

test("folder and period limits apply together with the query", () => {
  const index = new FileIndex();
  index.replace([file("2026/계약/용역 계약서.hwp", 20), file("2026/계약금/계약금.xlsx", 30), file("계약 양식.hwp", 40)]);
  const search = (options: object) => index.search({ query: "계약", category: "all", rootId: "", fullPath: false, ...options }).entries.map((entry) => entry.name);
  assert.deepEqual(search({ rootId: "r", folder: "2026/계약" }), ["용역 계약서.hwp"]);
  assert.deepEqual(search({ modifiedAfter: 30 }).sort(), ["계약 양식.hwp", "계약금.xlsx"].sort());
  assert.equal(search({}).length, 3);
});

test("document numbers typed without separators are found and highlighted", () => {
  const index = new FileIndex();
  index.replace([file("도면/ABC-123-MD_045.dwg"), file("도면/ABC-129.dwg")]);
  assert.deepEqual(index.search({ query: "abc123", mode: "initials", category: "all", rootId: "", fullPath: false }).entries.map((entry) => entry.name), ["ABC-123-MD_045.dwg"]);
  assert.deepEqual(highlightRanges("ABC-123-MD_045.dwg", "abc123md"), [[0, 10]]);
  assert.deepEqual(highlightRanges("A1 B2.txt", "1b2"), []);
});

test("sentences found in documents highlight only the words searched in the body", () => {
  assert.deepEqual(highlightRanges("위약금은 계약 금액의 10%", "위약금 ext:docx", "initials", "content"), [[0, 3]]);
  assert.deepEqual(highlightRanges("위약금은 계약 금액의 10%", "content:계약", "initials", "content"), [[5, 7]]);
  assert.deepEqual(highlightRanges("계약.docx", "content:계약", "initials", "name"), []);
});

test("office files used at work count as documents", () => {
  for (const name of ["a.hwp", "b.hwpx", "c.xlsm", "d.pps", "e.show", "f.dwg", "g.msg"]) assert.equal(categoryOf(file(name)), "document", name);
  assert.equal(categoryOf(file("h.egg")), "archive");
});
