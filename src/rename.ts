import { RE2JS } from "re2js";
import type { RenameRule } from "./types";

// 두 운영체제에서 사용할 수 있는 단일 파일명을 검증한다.
export function validateName(name: string): void {
  if (
    typeof name !== "string" ||
    !name ||
    name.length > 240 ||
    new TextEncoder().encode(name).length > 240 ||
    /[<>:"/\\|?*\x00-\x1f]/.test(name) ||
    /[. ]$/.test(name) ||
    name === "." ||
    name === ".." ||
    /^(con|prn|aux|nul|conin\$|conout\$|com[1-9¹²³]|lpt[1-9¹²³])(?:\.|$)/i.test(name) ||
    name === ".every-directory-trash" ||
    name.startsWith(".ed-work-")
  )
    throw new Error("파일명에 사용할 수 없는 문자 또는 예약 이름이 있습니다.");
}

// 정규식 치환·접두사·접미사·번호로 일괄 이름 변경 결과를 계산한다.
export function renamePreview(
  entries: { name: string; kind: "file" | "directory" }[],
  rule: RenameRule,
): string[] {
  if (
    !rule ||
    typeof rule.find !== "string" ||
    typeof rule.replace !== "string" ||
    typeof rule.prefix !== "string" ||
    typeof rule.suffix !== "string" ||
    rule.find.length > 512 ||
    rule.replace.length > 240 ||
    !Number.isInteger(rule.start) ||
    rule.start < 0 ||
    rule.start > 1000000 ||
    !Number.isInteger(rule.padding) ||
    rule.padding < 1 ||
    rule.padding > 8
  )
    throw new Error("이름 변경 규칙이 올바르지 않습니다.");
  const pattern = rule.find
    ? RE2JS.compile(
        rule.regex
          ? rule.find
          : rule.find.replace(/[.*+?^${}()|[\]\\]/g, "\\$&"),
        rule.caseSensitive ? 0 : RE2JS.CASE_INSENSITIVE,
      )
    : undefined;
  const names = entries.map((entry, index) => {
    const dot =
      entry.kind === "file" && rule.preserveExtension
        ? entry.name.lastIndexOf(".")
        : -1;
    const stem = dot > 0 ? entry.name.slice(0, dot) : entry.name;
    const extension = dot > 0 ? entry.name.slice(dot) : "";
    const replaced = pattern
      ? pattern
          .matcher(stem)
          .replaceAll(rule.regex ? rule.replace : () => rule.replace)
      : stem;
    const sequence = rule.number
      ? String(rule.start + index).padStart(rule.padding, "0")
      : "";
    const name = rule.prefix + replaced + rule.suffix + sequence + extension;
    validateName(name);
    return name;
  });
  if (new Set(names.map(sameName)).size !== names.length)
    throw new Error(
      "변경 후 이름이 중복됩니다. 번호 또는 다른 규칙을 지정해 주세요.",
    );
  return names;
}

// 대소문자와 한글 조합 방식만 다른 이름은 같은 이름으로 본다.
const sameName = (name: string) => name.normalize("NFC").toLowerCase();

// 엑셀이나 메모에서 붙여넣은 목록으로 새 이름을 정한다. 한 칸이면 고른 순서대로, 두 칸이면 ‘현재 이름 → 새 이름’으로 본다.
export function namesFromList(
  entries: { name: string; kind: "file" | "directory" }[],
  text: string,
  keepExtension = true,
): string[] {
  const extension = (entry: { name: string; kind: string }) => {
    const dot = entry.kind === "file" ? entry.name.lastIndexOf(".") : -1;
    return dot > 0 ? entry.name.slice(dot) : "";
  };
  const lines = text.split(/\r\n|\r|\n/).map((line) => line.split("\t").map((cell) => cell.trim()));
  while (lines.length && !lines.at(-1)!.some(Boolean)) lines.pop();
  if (!lines.length) throw new Error("새 이름을 한 줄에 하나씩 붙여넣어 주세요.");
  let names: string[];
  if (lines.some((cells) => cells[1])) {
    // 확장자를 뺀 현재 이름으로 적었어도 고른 항목에서 하나로 정해지면 받아들인다.
    names = entries.map((entry) => entry.name);
    for (const [current, next] of lines) {
      if (!current || !next) continue;
      const key = sameName(current);
      const exact = entries.findIndex((entry) => sameName(entry.name) === key);
      const stems = entries.flatMap((entry, index) => sameName(entry.name.slice(0, entry.name.length - extension(entry).length)) === key ? [index] : []);
      const index = exact >= 0 ? exact : stems.length === 1 ? stems[0] : -1;
      if (index < 0) throw new Error(`목록의 ‘${current}’은(는) 고른 항목에 없습니다.`);
      names[index] = next;
    }
  } else {
    names = lines.map(([name]) => name ?? "");
    if (names.length !== entries.length) throw new Error(`고른 항목은 ${entries.length}개인데 새 이름은 ${names.length}줄입니다.`);
    const blank = names.indexOf("");
    if (blank >= 0) throw new Error(`${blank + 1}번째 줄이 비어 있습니다.`);
  }
  names = names.map((name, index) => {
    const original = extension(entries[index]);
    const full = keepExtension && !sameName(name).endsWith(sameName(original)) ? name + original : name;
    try {
      validateName(full);
    } catch {
      throw new Error(`‘${full}’은(는) 파일 이름으로 쓸 수 없습니다. \\ / : * ? " < > | 문자와 끝의 마침표는 쓸 수 없습니다.`);
    }
    return full;
  });
  const repeated = names.find((name, index) => names.findIndex((other) => sameName(other) === sameName(name)) !== index);
  if (repeated) throw new Error(`새 이름 ‘${repeated}’이(가) 두 번 나옵니다.`);
  return names;
}

// 같은 폴더에 겹치지 않는 이름을 고른다. 파일은 확장자 앞에 " (2)"처럼 번호를 붙인다.
export function uniqueName(base: string, taken: Iterable<string>, folder = false): string {
  const names = new Set([...taken].map((name) => name.toLocaleLowerCase()));
  if (!names.has(base.toLocaleLowerCase())) return base;
  const dot = folder ? -1 : base.lastIndexOf(".");
  const stem = dot > 0 ? base.slice(0, dot) : base;
  const extension = dot > 0 ? base.slice(dot) : "";
  for (let number = 2; ; number++) {
    const name = `${stem} (${number})${extension}`;
    if (!names.has(name.toLocaleLowerCase())) return name;
  }
}
