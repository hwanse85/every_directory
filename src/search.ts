import {visibleFile} from "./preferences";
import { RE2JS } from "re2js";
import { normalizeSearchInput } from "./quickSearch";
import { correctedQuery } from "./keyboard";
import { searchColumnOptions, searchColumnValue } from "./searchColumns";
import type {
  FileCategory,
  FileEntry,
  ConnectedRoot,
  SearchOptions,
  SearchResult,
} from "./types";

// 파일 이름 비교: 숫자는 자연 순서(2 < 10), 기호 → 숫자 → 영문 → 한글 순서.
// 한국어 규칙("ko")은 한글을 영문보다 앞에 두어 검색 결과(Rust)·Windows 탐색기와 순서가 달랐다.
// "und"(언어 미지정)는 한국어 Windows에서 기본 언어인 ko-KR로 풀려 같은 문제가 남으므로 "en"을 명시한다.
export const fileCollator = new Intl.Collator("en", { numeric: true });

// 파일 유형별 확장자. 엔진(src-tauri/src/search.rs)의 목록과 같게 유지한다.
const extensions: Record<Exclude<FileCategory, "all" | "folder">, string[]> = {
  document: "pdf doc docx docm dot dotx rtf hwp hwpx hwt txt md xls xlsx xlsm xlsb xlt xltx csv tsv ppt pptx pptm pps ppsx pot potx odt ods odp show cell msg eml dwg dxf dgn".split(" "),
  image: "png jpg jpeg gif svg webp avif heic bmp tif tiff ico fig psd ai".split(" "),
  code: "js jsx ts tsx py json html css scss go rs java yml yaml sh xml sql ipynb c h cpp cs bat ps1".split(" "),
  audio: "mp3 wav flac m4a ogg mp4 mov webm avi mkv wmv".split(" "),
  archive: "zip 7z rar tar gz tgz alz egg".split(" "),
};

// 한글 조합과 대소문자 차이를 정규화한다.
export function normalize(value: string): string {
  return value.normalize("NFC").toLocaleLowerCase();
}

// 파일 확장자와 폴더 여부로 표시 유형을 구한다.
export function categoryOf(entry: FileEntry): FileCategory {
  if (entry.kind === "directory") return "folder";
  return (
    (Object.keys(extensions) as (keyof typeof extensions)[]).find((key) =>
      extensions[key].includes(entry.extension),
    ) ?? "all"
  );
}

// 문자열을 중복 없는 3글자 검색 키로 분해한다.
function trigrams(value: string): string[] {
  const keys = new Set<string>();
  for (let i = 0; i <= value.length - 3; i++) keys.add(value.slice(i, i + 3));
  return [...keys];
}

const initials = "ㄱㄲㄴㄷㄸㄹㅁㅂㅃㅅㅆㅇㅈㅉㅊㅋㅌㅍㅎ";

// 초성 검색에서 글자 사이에 있어도 무시하는 공백·구분 기호다(Rust 검색과 같은 목록).
const extraSeparators = "·•…、。「」『』【】〔〕（）［］｛｝～〜‐–—‘’“”";
const asciiSeparators = Array.from({ length: 128 }, (_, code) => String.fromCharCode(code)).filter((char) => /[!-/:-@[-`{-~]/.test(char)).join("");
const separatorChars = asciiSeparators + extraSeparators;
const separatorRun = `[\\s\\p{Z}${Array.from(asciiSeparators, (char) => `\\${char}`).join("")}${extraSeparators}]*`;

// 공백·구분 기호인지 확인한다.
export function isSeparator(char: string): boolean {
  return /\s/u.test(char) || separatorChars.includes(char);
}

// 공백·구분 기호를 빼고 한글 음절을 초성으로 바꿔 띄어쓰기·구분자 차이를 무시한다.
export function choseong(value: string): string {
  return Array.from(Array.from(normalize(value)).filter((char) => !isSeparator(char)).join(""), (char) => {
    const offset = char.charCodeAt(0) - 0xac00;
    return offset >= 0 && offset <= 11171
      ? initials[Math.floor(offset / 588)]
      : char;
  }).join("");
}

// 리터럴 문자를 정규식 메타문자로 해석하지 않도록 보호한다.
function escapePattern(value: string): string {
  return value.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
}

// 초성 하나를 그 초성으로 시작하는 음절 범위와 함께 일치시키는 정규식 조각이다.
function initialClass(index: number): string {
  const start = 0xac00 + index * 588;
  return `[${initials[index]}${String.fromCharCode(start)}-${String.fromCharCode(start + 587)}]`;
}

// 받침 번호 → [남는 받침 번호, 다음 글자 첫소리 번호]. 겹받침은 뒤 자음만 다음 글자로 넘어간다.
const composingSplit: Record<number, [number, number]> = {
  1: [0, 0], 2: [0, 1], 3: [1, 9], 4: [0, 2], 5: [4, 12], 6: [4, 18], 7: [0, 3], 8: [0, 5], 9: [8, 0],
  10: [8, 6], 11: [8, 7], 12: [8, 9], 13: [8, 16], 14: [8, 17], 15: [8, 18], 16: [0, 6], 17: [0, 7],
  18: [17, 9], 19: [0, 9], 20: [0, 10], 21: [0, 11], 22: [0, 12], 23: [0, 14], 24: [0, 15], 25: [0, 16],
  26: [0, 17], 27: [0, 18],
};

// 입력 중인 마지막 음절의 받침이 다음 글자 첫소리일 수 있으면 그 경우의 정규식을 만든다(예: 보곳 → 보고 + ㅅ…).
function composingAlternative(char: string): string | undefined {
  const offset = char.charCodeAt(0) - 0xac00;
  if (offset < 0 || offset > 11171) return undefined;
  const split = composingSplit[offset % 28];
  if (!split) return undefined;
  const base = String.fromCharCode(0xac00 + offset - (offset % 28) + split[0]);
  return `${escapePattern(base)}${separatorRun}${initialClass(split[1])}`;
}

// 문서 번호를 하이픈·밑줄·점 없이 입력해도 이름의 구분 기호를 건너뛰어 맞춘다(엔진과 같은 조건: 숫자가 든 영문·숫자 네 글자 이상).
function numberPattern(text: string): RE2JS | undefined {
  const letters = Array.from(text).filter((letter) => !separatorChars.includes(letter) && letter !== " ");
  if (!/^[\x20-\x7e]*\d[\x20-\x7e]*$/.test(text) || letters.length < 4) return undefined;
  return RE2JS.compile(letters.map(escapePattern).join(separatorRun), RE2JS.CASE_INSENSITIVE);
}

// 입력한 초성만 한글 음절 범위로 펼쳐 일반 검색과 함께 적용한다.
// 한글이 들어간 검색어는 글자 사이의 공백·구분 기호를 건너뛰고, 입력 중인 마지막 음절의 받침도 다음 글자 첫소리로 본다.
export function initialPattern(value: string): RE2JS | undefined {
  const text = normalizeSearchInput(value, "initials");
  const hasInitial = Array.from(text).some((letter) =>
    initials.includes(letter),
  );
  const wildcard = /[*?]/.test(text);
  const korean = hasInitial || /[가-힣]/.test(text);
  if (!korean && !wildcard) return numberPattern(text);
  const letters = Array.from(korean ? text.replace(/\s/gu, "") : text);
  let lastLetter = letters.length - 1;
  while (lastLetter >= 0 && /[*?]/.test(letters[lastLetter])) lastLetter--;
  const parts = letters.map((letter, position) => {
    const index = initials.indexOf(letter);
    if (index >= 0) return initialClass(index);
    if (letter === "*") return ".*";
    if (letter === "?") return ".";
    const alternative = korean && position === lastLetter ? composingAlternative(letter) : undefined;
    return alternative ? `(?:${escapePattern(letter)}|${alternative})` : escapePattern(letter);
  });
  const pattern = parts.join(korean ? separatorRun : "");
  return RE2JS.compile(
    wildcard ? `^${pattern}$` : pattern,
    RE2JS.CASE_INSENSITIVE | RE2JS.DOTALL,
  );
}

// 폴더 필터도 메인 검색과 같은 초성·혼합 검색 규칙을 사용한다.
export function filenameFilter(query: string): (name: string) => boolean {
  const words = normalizeSearchInput(normalize(query), "initials")
    .trim()
    .split(/\s+/)
    .filter(Boolean);
  const patterns = words.map(initialPattern);
  return (name) => {
    const value = normalize(name);
    return words.every(
      (word, index) => patterns[index]?.test(value) ?? value.includes(word),
    );
  };
}

function initialGrams(value: string): string[] {
  const chars = Array.from(value);
  const keys = new Set<string>();
  for (const width of [2, 3])
    for (let index = 0; index <= chars.length - width; index++)
      keys.add(chars.slice(index, index + width).join(""));
  return [...keys].filter((key) => /[ㄱ-ㅎ]/.test(key));
}

// 길이 차이와 편집 거리로 오타와 인접 글자 바뀜의 유사도를 계산한다.
function editDistance(left: string, right: string, maximum: number): number {
  if (Math.abs(left.length - right.length) > maximum) return maximum + 1;
  let previous = Array.from({ length: right.length + 1 }, (_, i) => i);
  let before = previous;
  for (let i = 1; i <= left.length; i++) {
    const current = [i];
    let minimum = i;
    for (let j = 1; j <= right.length; j++) {
      let value = Math.min(
        current[j - 1] + 1,
        previous[j] + 1,
        previous[j - 1] + Number(left[i - 1] !== right[j - 1]),
      );
      if (
        i > 1 &&
        j > 1 &&
        left[i - 1] === right[j - 2] &&
        left[i - 2] === right[j - 1]
      )
        value = Math.min(value, before[j - 2] + 1);
      current[j] = value;
      minimum = Math.min(minimum, value);
    }
    if (minimum > maximum) return maximum + 1;
    before = previous;
    previous = current;
  }
  return previous[right.length];
}

// 정확한 부분 일치를 우선하고 단어 단위의 제한된 오타를 허용한다.
function fuzzyScore(word: string, value: string): number {
  if (value.includes(word)) return 0;
  if (word.length < 3 || word.length > 64) return Infinity;
  const maximum = word.length >= 6 ? 2 : 1;
  let best = maximum + 1;
  for (const part of value.split(/[\s._/\\()\[\]{}-]+/u)) {
    best = Math.min(best, editDistance(word, part, maximum));
    if (best === 1) break;
  }
  return best <= maximum ? best : Infinity;
}

// 파일명 역색인과 폴더별 목록을 메모리에서 관리한다.
export class FileIndex {
  entries: FileEntry[] = [];
  private names: string[] = [];
  private paths: string[] = [];
  private grams = new Map<string, number[]>();
  private initialGrams = new Map<string, number[]>();
  private children = new Map<string, FileEntry[]>();
  private roots = new Map<string, ConnectedRoot>();
  setRoots(roots:ConnectedRoot[]):void {this.roots=new Map(roots.map(root=>[root.id,root]));}

  // 완료된 스냅샷으로 검색 키와 탐색 목록을 교체한다.
  replace(entries: FileEntry[]): void {
    this.entries = entries;
    this.names = entries.map((entry) => normalize(entry.name));
    this.paths = entries.map((entry) => normalize(entry.path));
    this.grams.clear();
    this.initialGrams.clear();
    this.children.clear();
    entries.forEach((entry, i) => {
      for (const gram of initialGrams(choseong(entry.path))) {
        const list = this.initialGrams.get(gram);
        if (list) list.push(i);
        else this.initialGrams.set(gram, [i]);
      }
      for (const gram of trigrams(this.names[i])) {
        const list = this.grams.get(gram);
        if (list) list.push(i);
        else this.grams.set(gram, [i]);
      }
      const key = `${entry.rootId}\0${entry.parent}`;
      const siblings = this.children.get(key);
      if (siblings) siblings.push(entry);
      else this.children.set(key, [entry]);
    });
  }

  // 결과가 없으면 한/영 자판을 바꾼 검색어로 한 번 더 찾고, 찾았을 때만 그 결과를 쓴다.
  search(options: SearchOptions): SearchResult {
    const result = this.searchOnce(options);
    const mode = options.mode ?? "initials";
    if (result.total || result.partial || options.noCorrect || !["normal", "initials", "fuzzy"].includes(mode)) return result;
    const corrected = correctedQuery(options.query);
    if (!corrected) return result;
    const found = this.searchOnce({ ...options, query: corrected });
    return found.total ? { ...found, corrected } : result;
  }

  // 검색 방식을 적용하고 시간 한도를 넘기면 부분 결과임을 명시한다.
  private searchOnce(options: SearchOptions): SearchResult {
    const started = performance.now();
    const mode = options.mode ?? "initials";
    if (options.query.length > 512)
      throw new Error("검색어는 512자까지 입력할 수 있습니다.");
    const sensitive = options.caseSensitive && mode !== "initials";
    const query = options.query.normalize("NFC");
    const rawTokens = query.match(/"[^"]*"|\S+/g) ?? [];
    const exts =
      mode === "regex"
        ? []
        : rawTokens
            .filter((t) => /^ext:/i.test(t))
            .flatMap((t) => normalize(t.slice(4)).split(/[;,]/))
            .map((t) => t.replace(/^\./, ""));
    const words =
      mode === "regex"
        ? [query]
        : rawTokens
            .filter((t) => !/^ext:/i.test(t))
            .map((t) => t.replace(/^"|"$/g, ""))
            .map((t) =>
              sensitive ? t : normalizeSearchInput(normalize(t), mode),
            );
    let regex: RE2JS | undefined;
    let wildcards: RE2JS[] = [];
    const initialPatterns =
      mode === "initials" ? words.map(initialPattern) : [];
    try {
      if (mode === "regex")
        regex = RE2JS.compile(query, sensitive ? 0 : RE2JS.CASE_INSENSITIVE);
      if (mode === "wildcard")
        wildcards = words.map((word) =>
          RE2JS.compile(
            "^" +
              word
                .split("*")
                .map((part) => part.split("?").map(escapePattern).join("."))
                .join(".*") +
              "$",
            (sensitive ? 0 : RE2JS.CASE_INSENSITIVE) | RE2JS.DOTALL,
          ),
        );
    } catch (cause) {
      throw new Error(
        `정규식 오류: ${cause instanceof Error ? cause.message : String(cause)}. RE2 문법을 사용하며 전후방 탐색과 역참조는 지원하지 않습니다.`,
      );
    }
    let candidates: number[] | undefined;
    if (mode === "initials") {
      for (const word of words)
        for (const literal of word.split(/[*?]/)) {
          const korean = /[ㄱ-ㅎ가-힣]/.test(literal);
          const keys = korean
            ? initialGrams(choseong(literal))
            : !options.fullPath && !numberPattern(literal)
              ? trigrams(literal)
              : [];
          for (const gram of keys) {
            const list =
              (korean ? this.initialGrams : this.grams).get(gram) ?? [];
            if (!candidates || list.length < candidates.length)
              candidates = list;
          }
        }
    }
    if (!options.fullPath && (mode === "normal" || mode === "wildcard")) {
      const literals =
        mode === "normal" ? words : words.flatMap((word) => word.split(/[*?]/));
      for (const word of literals) {
        for (const gram of trigrams(normalize(word))) {
          const list = this.grams.get(gram) ?? [];
          if (!candidates || list.length < candidates.length) candidates = list;
        }
      }
    }
    const matches: { entry: FileEntry; score: number; order: number }[] = [];
    let total = 0;
    let scanned = 0;
    let partial = false;
    const count = candidates?.length ?? this.entries.length;
    const limit = Math.max(1, Math.min(1000, options.limit ?? 500));
    if(options.offset!==undefined&&(!Number.isInteger(options.offset)||options.offset<0))throw new Error("페이지 위치가 올바르지 않습니다.");
    if(options.sortBy!==undefined&&!searchColumnOptions.some(column=>column.id===options.sortBy))throw new Error("지원하지 않는 정렬 항목입니다.");
    const offset=Math.min(options.offset??0,this.entries.length);
    for (let n = 0; n < count; n++) {
      if (n % 128 === 0 && performance.now() - started > 650) {
        partial = true;
        break;
      }
      scanned++;
      const i = candidates ? candidates[n] : n;
      const entry = this.entries[i];
      if(!visibleFile(entry,{showHidden:options.showHidden??false,showTemporary:options.showTemporary??false,showRecycleBin:options.showRecycleBin??false}))continue;
      if (options.rootId && entry.rootId !== options.rootId) continue;
      if (options.rootId && options.folder && !entry.path.startsWith(`${options.folder}/`)) continue;
      if (options.modifiedAfter !== undefined && (entry.modified ?? 0) < options.modifiedAfter) continue;
      if (options.category !== "all" && categoryOf(entry) !== options.category)
        continue;
      if (
        exts.length &&
        (entry.kind !== "file" || !exts.includes(entry.extension))
      )
        continue;
      const value =
        sensitive || mode === "regex"
          ? (options.fullPath ? entry.path : entry.name).normalize("NFC")
          : options.fullPath
            ? this.paths[i]
            : this.names[i];
      let score = 0;
      const matched =
        mode === "regex"
          ? regex!.test(value)
          : mode === "wildcard"
            ? wildcards.every((pattern) => pattern.test(value))
            : mode === "fuzzy"
              ? words.every((word) => {
                  const next = fuzzyScore(word, value);
                  score += next;
                  return Number.isFinite(next);
                })
              : words.every(
                  (word, index) =>
                    initialPatterns[index]?.test(value) ?? value.includes(word),
                );
      if (!matched) continue;
      total++;
      if (options.sortBy || mode === "fuzzy" || matches.length < offset+limit)
        matches.push({ entry, score, order: i });
    }
    if(options.sortBy){
      const key=options.sortBy;
      matches.sort((a,b)=>{
        const first=searchColumnValue(a.entry,this.roots.get(a.entry.rootId),key);
        const second=searchColumnValue(b.entry,this.roots.get(b.entry.rootId),key);
        return Number(b.entry.kind==="directory")-Number(a.entry.kind==="directory")||
          (typeof first==="number"&&typeof second==="number"?first-second:fileCollator.compare(String(first),String(second)))*(options.descending?-1:1)||fileCollator.compare(a.entry.id,b.entry.id);
      });
    }else if (mode === "fuzzy")
      matches.sort((a, b) => a.score - b.score || a.order - b.order);
    return {
      entries: matches.slice(offset, offset+limit).map((match) => match.entry),
      total,
      elapsed: performance.now() - started,
      partial,
      scanned,
    };
  }

  // 지정한 폴더의 바로 아래 항목만 정렬해 반환한다.
  list(rootId: string, path: string): FileEntry[] {
    return [...(this.children.get(`${rootId}\0${path}`) ?? [])].sort(
      (a, b) =>
        Number(b.kind === "directory") - Number(a.kind === "directory") ||
        fileCollator.compare(a.name, b.name),
    );
  }
}
