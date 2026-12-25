import assert from "node:assert/strict";
import test from "node:test";
import { folderRows, parseFolders } from "../src/folderList";
import { namesFromList } from "../src/rename";

test("cells copied from Excel become nested folders", () => {
  // 병합된 셀은 첫 칸만 값이 있고 나머지는 비어서 복사된다.
  const plan = parseFolders("01_기획\t회의록\r\n\t보고서\t초안\r\n\t\t최종\r\n02_설계\t도면\r\n\r\n");
  assert.deepEqual(plan, { folders: ["01_기획/회의록", "01_기획/보고서/초안", "01_기획/보고서/최종", "02_설계/도면"], errors: [] });
  assert.deepEqual(folderRows(plan.folders).map((row) => `${"  ".repeat(row.depth)}${row.name}`),
    ["01_기획", "  회의록", "  보고서", "    초안", "    최종", "02_설계", "  도면"]);
});

test("notes can use slashes, and repeated lines are kept once", () => {
  assert.deepEqual(parseFolders("계약\n계약/2026\n계약\\2027\n 계약 / 2026 \nABC\nabc").folders, ["계약", "계약/2026", "계약/2027", "ABC"]);
  // 나중에 나온 하위 폴더도 같은 상위 폴더 밑에 보인다.
  assert.deepEqual(folderRows(["가/1", "나", "가/2"]).map((row) => row.path), ["가", "가/1", "가/2", "나"]);
});

test("lines that cannot become folders are reported by number", () => {
  const plan = parseFolders("정상\n나쁜:이름\n\t\t어디 아래\n../밖\n끝.\n");
  assert.deepEqual(plan.folders, ["정상"]);
  assert.deepEqual(plan.errors.map((error) => error.line), [2, 3, 4, 5]);
  assert.match(plan.errors[1].message, /앞쪽 칸/);
  assert.match(parseFolders(Array.from({ length: 1001 }, (_, index) => `폴더 ${index}`).join("\n")).errors[0].message, /1,000개/);
});

const files = [
  { name: "IMG_01.JPG", kind: "file" as const },
  { name: "보고서.hwp", kind: "file" as const },
  { name: "자료 v1.0", kind: "directory" as const },
];

test("a one-column list renames in the shown order and keeps extensions", () => {
  assert.deepEqual(namesFromList(files, "현장 전경\n보고서 v1.2\n자료 모음\n"), ["현장 전경.JPG", "보고서 v1.2.hwp", "자료 모음"]);
  assert.deepEqual(namesFromList(files, "a.jpg\r\nb.HWP\r\nc"), ["a.jpg", "b.HWP", "c"]);
  assert.deepEqual(namesFromList(files, "a.png\nb\nc", false), ["a.png", "b", "c"]);
});

test("a two-column list matches the current names", () => {
  assert.deepEqual(namesFromList(files, "보고서.hwp\t최종 보고서\nIMG_01\t전경\n"), ["전경.JPG", "최종 보고서.hwp", "자료 v1.0"]);
  assert.throws(() => namesFromList(files, "없는 파일.hwp\t새 이름"), /‘없는 파일.hwp’/);
});

test("a list that does not fit is explained", () => {
  assert.throws(() => namesFromList(files, ""), /한 줄에 하나씩/);
  assert.throws(() => namesFromList(files, "하나\n둘"), /3개인데 새 이름은 2줄/);
  assert.throws(() => namesFromList(files, "하나\n\n셋"), /2번째 줄/);
  assert.throws(() => namesFromList(files, "하나\n둘?\n셋"), /둘\?/);
  assert.throws(() => namesFromList([files[0], { name: "b.jpg", kind: "file" }], "같음\n같음"), /두 번/);
});
