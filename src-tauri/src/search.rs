use crate::{
    model::{Entry, Root, SearchOptions, SearchResult},
    query::{squeeze, Item, Query},
    table::{letters, Record, Table, DIRECTORY, DOTTED, HIDDEN, READONLY, RECYCLED, TEMPORARY},
};
use memchr::memmem::Finder;
use regex::{Regex, RegexBuilder};
use std::{
    cmp::{Ordering, Reverse},
    collections::HashMap,
    path::Path,
    sync::atomic::{AtomicBool, AtomicUsize, Ordering as Atomic},
    time::{Duration, Instant},
};
use unicode_normalization::UnicodeNormalization;

// 한글 조합과 영문 대소문자를 검색용으로 통일한다.
pub fn normalize(value: &str) -> String {
    value.nfc().collect::<String>().to_lowercase()
}

// 초성 검색에서 건너뛰는 구분자 중 공백·ASCII 기호 외에 자주 쓰는 전각·한글 문장 부호다.
const EXTRA_SEPARATORS: &str = "·•…、。「」『』【】〔〕（）［］｛｝～〜‐–—‘’“”";

// 초성 검색에서 글자 사이에 있어도 무시하는 공백·구분 기호인지 확인한다.
pub fn is_separator(c: char) -> bool {
    c.is_whitespace() || c.is_ascii_punctuation() || EXTRA_SEPARATORS.contains(c)
}

// 구분 기호가 0개 이상 이어지는 부분과 일치하는 정규식 조각이다.
fn separator_run() -> String {
    let symbols: String = (0u8..128)
        .map(char::from)
        .filter(char::is_ascii_punctuation)
        .chain(EXTRA_SEPARATORS.chars())
        .map(|c| regex::escape(&c.to_string()))
        .collect();
    format!("[\\s{symbols}]*")
}

// 공백·구분 기호를 빼고 한글 음절을 초성으로 바꿔 띄어쓰기·구분자 차이를 무시한다.
pub fn initials(value: &str) -> String {
    let consonants: Vec<char> = "ㄱㄲㄴㄷㄸㄹㅁㅂㅃㅅㅆㅇㅈㅉㅊㅋㅌㅍㅎ".chars().collect();
    normalize(value)
        .chars()
        .filter(|c| !is_separator(*c))
        .map(|c| {
            let code = c as u32;
            if (0xac00..=0xd7a3).contains(&code) {
                consonants[((code - 0xac00) / 588) as usize]
            } else {
                c
            }
        })
        .collect()
}

// IME가 합친 자음 겹받침을 검색에 사용하는 개별 초성으로 복원한다.
pub fn split_consonants(value: &str) -> String {
    let leading: Vec<char> = "ㄱㄲㄴㄷㄸㄹㅁㅂㅃㅅㅆㅇㅈㅉㅊㅋㅌㅍㅎ".chars().collect();
    let trailing: Vec<char> = "ㄱㄲㄳㄴㄵㄶㄷㄹㄺㄻㄼㄽㄾㄿㅀㅁㅂㅄㅅㅆㅇㅈㅊㅋㅌㅍㅎ"
        .chars()
        .collect();
    value
        .nfc()
        .map(|original| {
            let c = if ('\u{ffa1}'..='\u{ffbe}').contains(&original) {
                original.to_string().nfkc().next().unwrap_or(original)
            } else {
                original
            };
            match c as u32 {
                0x1100..=0x1112 => leading[c as usize - 0x1100],
                0x11a8..=0x11c2 => trailing[c as usize - 0x11a8],
                0x111a => 'ㅀ',
                0x1121 => 'ㅄ',
                _ => c,
            }
        })
        .collect::<String>()
        .chars()
        .map(|c| match c {
            'ㄳ' => "ㄱㅅ".into(),
            'ㄵ' => "ㄴㅈ".into(),
            'ㄶ' => "ㄴㅎ".into(),
            'ㄺ' => "ㄹㄱ".into(),
            'ㄻ' => "ㄹㅁ".into(),
            'ㄼ' => "ㄹㅂ".into(),
            'ㄽ' => "ㄹㅅ".into(),
            'ㄾ' => "ㄹㅌ".into(),
            'ㄿ' => "ㄹㅍ".into(),
            'ㅀ' => "ㄹㅎ".into(),
            'ㅄ' => "ㅂㅅ".into(),
            _ => c.to_string(),
        })
        .collect()
}

// 초성 하나를 그 초성으로 시작하는 음절 범위와 함께 일치시키는 정규식 조각이다.
fn initial_class(index: usize) -> String {
    let consonant = "ㄱㄲㄴㄷㄸㄹㅁㅂㅃㅅㅆㅇㅈㅉㅊㅋㅌㅍㅎ".chars().nth(index).unwrap();
    let first = char::from_u32(0xac00 + index as u32 * 588).unwrap();
    let last = char::from_u32(first as u32 + 587).unwrap();
    format!("[{consonant}{first}-{last}]")
}

// 영문·숫자 이름을 단어로 나눠 첫 글자만 모은 약어를 만든다. 확장자는 뺀다.
// 예: MyBigReport.pdf → mbr, user_build_script.sh → ubs, HTMLParser → hp, report2026v2 → r2v2
pub fn acronym(name: &str) -> String {
    let stem = match name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() && (1..=8).contains(&ext.len()) && ext.chars().all(|c| c.is_ascii_alphanumeric()) => stem,
        _ => name,
    };
    let chars: Vec<char> = stem.chars().collect();
    let mut out = String::new();
    for (i, &c) in chars.iter().enumerate() {
        if !c.is_alphanumeric() {
            continue;
        }
        let previous = i.checked_sub(1).map(|p| chars[p]);
        let next = chars.get(i + 1).copied();
        let start = match previous {
            None => true,
            Some(p) if !p.is_alphanumeric() => true,
            Some(p) if p.is_ascii_digit() != c.is_ascii_digit() => true,
            Some(p) if p.is_lowercase() && c.is_uppercase() => true,
            // 대문자 묶음 다음의 새 단어(HTMLParser의 P)
            Some(p) if p.is_uppercase() && c.is_uppercase() && next.is_some_and(char::is_lowercase) => true,
            _ => false,
        };
        if start && c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        }
    }
    if out.len() >= 2 { out } else { String::new() }
}

// 약어로도 찾아볼 영문·숫자 검색어인지 확인한다(두 글자 이상, 16자 이하).
pub fn acronym_query(text: &str) -> bool {
    (2..=16).contains(&text.len()) && text.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit()) && text.chars().any(|c| c.is_ascii_lowercase())
}

// 받침이 다음 글자의 첫소리일 수 있는 음절을 (받침을 뗀 음절, 다음 첫소리 번호)로 나눈다.
// 예: '곳' → ('고', ㅅ), '값' → ('갑', ㅅ), '읠' → ('의', ㄹ)
fn composing_split(c: char) -> Option<(char, usize)> {
    let code = c as u32;
    if !(0xac00..=0xd7a3).contains(&code) {
        return None;
    }
    let jong = (code - 0xac00) % 28;
    // 받침 번호 → (남는 받침 번호, 다음 글자 첫소리 번호). 첫소리가 될 수 없는 받침은 없다.
    let (keep, initial) = match jong {
        1 => (0, 0), 2 => (0, 1), 3 => (1, 9), 4 => (0, 2), 5 => (4, 12), 6 => (4, 18),
        7 => (0, 3), 8 => (0, 5), 9 => (8, 0), 10 => (8, 6), 11 => (8, 7), 12 => (8, 9),
        13 => (8, 16), 14 => (8, 17), 15 => (8, 18), 16 => (0, 6), 17 => (0, 7), 18 => (17, 9),
        19 => (0, 9), 20 => (0, 10), 21 => (0, 11), 22 => (0, 12), 23 => (0, 14), 24 => (0, 15),
        25 => (0, 16), 26 => (0, 17), 27 => (0, 18),
        _ => return None,
    };
    Some((char::from_u32(code - jong + keep).unwrap(), initial))
}

// 입력 중인 마지막 음절의 받침이 다음 글자의 첫소리일 수 있으면 그 경우의 정규식을 만든다.
// 예: '보곳'(보고서를 치는 중) → '보고' + ㅅ으로 시작하는 음절, '값' → '갑' + ㅅ으로 시작하는 음절
fn composing_alternative(c: char, separators: &str) -> Option<String> {
    let (base, initial) = composing_split(c)?;
    Some(format!("{}{separators}{}", regex::escape(&base.to_string()), initial_class(initial)))
}

// 초성 검색에서 일치하는 값이 반드시 담고 있는 첫 글자 후보를 구한다.
// 첫 글자가 초성·와일드카드면 어떤 글자든 올 수 있으므로 빈 목록을 돌려준다.
pub fn initial_hint(value: &str) -> Vec<String> {
    let value = split_consonants(value);
    let consonants = "ㄱㄲㄴㄷㄸㄹㅁㅂㅃㅅㅆㅇㅈㅉㅊㅋㅌㅍㅎ";
    let korean = value.chars().any(|c| consonants.contains(c) || ('가'..='힣').contains(&c));
    let letters: Vec<char> = value.chars().filter(|c| !korean || !c.is_whitespace()).collect();
    let Some(&first) = letters.first() else { return vec![] };
    // 대소문자·호환 문자 차이가 생길 수 있는 영문 등은 정규식에 맡긴다.
    let syllable = ('가'..='힣').contains(&first);
    if !korean || consonants.contains(first) || matches!(first, '*' | '?') || (first.is_alphabetic() && !syllable) {
        return vec![];
    }
    let last = letters.iter().rposition(|c| !matches!(c, '*' | '?'));
    let mut hint = vec![first.to_string()];
    // 입력 중인 마지막 음절이면 받침을 뗀(또는 겹받침 앞부분만 남긴) 음절도 허용한다.
    if let Some((base, _)) = composing_split(first).filter(|_| last == Some(0)) {
        hint.push(base.to_string());
    }
    hint
}

// 일반 음절은 그대로 비교하고 입력된 초성만 해당 음절 범위와 함께 검색한다.
// 한글이 들어간 검색어는 글자 사이의 공백·구분 기호(_ - . [ ] 등)를 건너뛰고,
// 입력 중인 마지막 음절의 받침이 다음 글자 첫소리인 경우도 함께 찾는다.
pub fn initial_pattern(value: &str) -> Result<Option<regex::Regex>, String> {
    let value = split_consonants(value);
    let consonants = "ㄱㄲㄴㄷㄸㄹㅁㅂㅃㅅㅆㅇㅈㅉㅊㅋㅌㅍㅎ";
    let has_initial = value.chars().any(|c| consonants.contains(c));
    let wildcard = value.contains(['*', '?']);
    let korean = has_initial || value.chars().any(|c| ('가'..='힣').contains(&c));
    if !korean && !wildcard {
        return Ok(None);
    }
    let separators = if korean { separator_run() } else { String::new() };
    let letters: Vec<char> = value
        .chars()
        .filter(|c| !korean || !c.is_whitespace())
        .collect();
    let last_letter = letters.iter().rposition(|c| !matches!(c, '*' | '?'));
    let mut parts = vec![];
    for (position, &c) in letters.iter().enumerate() {
        let part = if let Some(index) = consonants.chars().position(|initial| initial == c) {
            initial_class(index)
        } else if c == '*' {
            ".*".into()
        } else if c == '?' {
            ".".into()
        } else if let Some(alternative) = (korean && Some(position) == last_letter)
            .then(|| composing_alternative(c, &separators))
            .flatten()
        {
            format!("(?:{}|{alternative})", regex::escape(&c.to_string()))
        } else {
            regex::escape(&c.to_string())
        };
        parts.push(part);
    }
    let body = parts.join(&separators);
    let pattern = if wildcard {
        format!("(?s)^{body}$")
    } else {
        body
    };
    RegexBuilder::new(&pattern)
        .case_insensitive(true)
        .size_limit(4_000_000)
        .build()
        .map(Some)
        .map_err(|error| error.to_string())
}

// 파일 유형별 확장자. 화면의 src/search.ts 목록과 같게 유지한다.
const CATEGORIES: [(&str, &str); 5] = [
    ("document", "pdf doc docx docm dot dotx rtf hwp hwpx hwt txt md xls xlsx xlsm xlsb xlt xltx csv tsv ppt pptx pptm pps ppsx pot potx odt ods odp show cell msg eml dwg dxf dgn"),
    ("image", "png jpg jpeg gif svg webp avif heic bmp tif tiff ico fig psd ai"),
    ("code", "js jsx ts tsx py json html css scss go rs java yml yaml sh xml sql ipynb c h cpp cs bat ps1"),
    ("audio", "mp3 wav flac m4a ogg mp4 mov webm avi mkv wmv"),
    ("archive", "zip 7z rar tar gz tgz alz egg"),
];

// 항목이 고른 유형(문서·이미지·폴더 등)에 드는지 본다.
pub(crate) fn in_category(directory: bool, extension: &str, group: &str) -> bool {
    if directory || group == "folder" {
        return directory && group == "folder";
    }
    CATEGORIES.iter().any(|(name, extensions)| *name == group && extensions.split(' ').any(|item| item == extension))
}

// 인접 글자 뒤바뀜을 포함한 편집 거리를 계산한다.
fn distance(a: &str, b: &str, maximum: usize) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    if a.len().abs_diff(b.len()) > maximum {
        return maximum + 1;
    }
    let mut previous: Vec<usize> = (0..=b.len()).collect();
    let mut before = previous.clone();
    for i in 1..=a.len() {
        let mut current = vec![i; b.len() + 1];
        for j in 1..=b.len() {
            current[j] = (current[j - 1] + 1)
                .min(previous[j] + 1)
                .min(previous[j - 1] + usize::from(a[i - 1] != b[j - 1]));
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                current[j] = current[j].min(before[j - 2] + 1);
            }
        }
        if *current.iter().min().unwrap_or(&0) > maximum {
            return maximum + 1;
        }
        before = previous;
        previous = current;
    }
    previous[b.len()]
}

// 정확한 포함 일치를 우선하고 단어별 오타를 제한한다.
pub(crate) fn fuzzy(word: &str, value: &str) -> Option<usize> {
    if value.contains(word) {
        return Some(0);
    }
    let count = word.chars().count();
    if !(3..=64).contains(&count) {
        return None;
    }
    let maximum = if count >= 6 { 2 } else { 1 };
    let best = value
        .split(|c: char| c.is_whitespace() || ". _/\\()[]{}-".contains(c))
        .map(|part| distance(word, part, maximum))
        .min()
        .unwrap_or(maximum + 1);
    (best <= maximum).then_some(best)
}

// Numeric filename segments sort naturally without allocating UTF-16 on each comparison.
fn logical_compare(first: &str, second: &str) -> Ordering {
    let (a,b)=(first.as_bytes(),second.as_bytes());let(mut i,mut j)=(0,0);
    while i<a.len() && j<b.len() {
        if a[i].is_ascii_digit() && b[j].is_ascii_digit() {
            let (start_i,start_j)=(i,j);
            while i<a.len() && a[i].is_ascii_digit(){i+=1;}
            while j<b.len() && b[j].is_ascii_digit(){j+=1;}
            let (mut x,mut y)=(start_i,start_j);
            while x<i && a[x]==b'0'{x+=1;}while y<j && b[y]==b'0'{y+=1;}
            let order=(i-x).cmp(&(j-y)).then_with(||a[x..i].cmp(&b[y..j])).then_with(||(i-start_i).cmp(&(j-start_j)));
            if order!=Ordering::Equal{return order;}
        }else{
            let order=a[i].cmp(&b[j]);if order!=Ordering::Equal{return order;}i+=1;j+=1;
        }
    }
    a.len().cmp(&b.len())
}

// 연결 폴더별 색인 표와 본문 색인을 함께 검색한다.
#[derive(Default)]
pub struct Index {
    pub tables: Vec<Table>,
    // 본문 색인: 항목 id → 소문자로 바꾼 본문
    pub(crate) content: HashMap<String, String>,
}

// 한 스레드가 한 번에 훑는 항목 수. 이만큼 볼 때마다 취소와 시간 제한을 확인한다.
const CHUNK: usize = 4096;
// 이보다 적으면 스레드를 나누지 않는다.
const PARALLEL: usize = 16 * CHUNK;

// 일치한 항목의 위치와 순위(작을수록 앞)
#[derive(Clone, Copy)]
struct Hit {
    rank: u64,
    modified: u64,
    table: u32,
    record: u32,
}

// 표 하나에서 검색할 범위와 먼저 보여 줄 항목이다.
struct Part<'a> {
    number: usize,
    table: &'a Table,
    // 표의 일부 폴더에서만 찾을 때 폴더별로 찾을 곳인지 표시한 값
    scope: Option<Vec<bool>>,
    // (폴더 번호, 이름) → 같은 검색어로 자주 고른 순위
    boosts: HashMap<(u32, &'a str), usize>,
}

// 검색 한 번의 조건을 미리 계산해 여러 스레드가 함께 쓴다.
struct Scan<'a> {
    options: &'a SearchOptions,
    expression: Option<Query>,
    regex: Option<Regex>,
    sensitive: bool,
    // (이름에 있어야 하는 글자, 경로까지 합쳐 있어야 하는 글자). OR 조건의 갈래마다 하나씩이다.
    letters: Vec<(u64, u64)>,
    needs_path: bool,
    needs_content: bool,
    // 검색어를 그대로 이은 값. 이름에 통째로 있으면 앞에 둔다.
    phrase: String,
    // phrase에서 띄어쓰기·구분 기호를 뺀 값과 그 글자 표시. 한 글자나 초성이면 비어 있다.
    squeezed: (String, u64),
    content: &'a HashMap<String, String>,
}

impl<'a> Scan<'a> {
    // 검색 조건을 확인하고 미리 계산한다.
    fn new(options: &'a SearchOptions, content: &'a HashMap<String, String>) -> Result<Self, String> {
        if options.query.chars().count() > 512 {
            return Err("검색어는 512자까지 입력해 주세요.".into());
        }
        if !["normal", "wildcard", "regex", "fuzzy", "initials"].contains(&options.mode.as_str()) {
            return Err("지원하지 않는 검색 방식입니다.".into());
        }
        if options.sort_by.as_deref().is_some_and(|key| !["name", "location", "type", "extension", "size", "modified", "created", "accessed", "attributes", "root", "fullPath"].contains(&key)) {
            return Err("지원하지 않는 정렬 항목입니다.".into());
        }
        let sensitive = options.case_sensitive && options.mode != "initials";
        let query: String = options.query.nfc().collect();
        let mut scan = Self { options, expression: None, regex: None, sensitive, letters: vec![(0, 0)], needs_path: options.full_path, needs_content: options.search_content, phrase: String::new(), squeezed: Default::default(), content };
        if options.mode == "regex" {
            let regex = RegexBuilder::new(&query).case_insensitive(!sensitive).size_limit(4_000_000).build();
            scan.regex = Some(regex.map_err(|e| format!("정규식 오류: {e}. 전후방 탐색과 역참조는 지원하지 않습니다."))?);
            return Ok(scan);
        }
        let expression = Query::parse(&query, &options.mode, sensitive)?;
        // 본문에서도 찾을 때는 이름에 없는 글자로 항목을 거를 수 없다.
        if !options.search_content {
            scan.letters = expression.letters(options.full_path);
        }
        scan.needs_path |= expression.uses_path();
        scan.needs_content |= expression.uses_content();
        scan.phrase = normalize(&expression.words().join(" "));
        // 초성은 이름에 그대로 적혀 있을 때만 앞에 둔다.
        let squeezed = squeeze(&scan.phrase);
        if squeezed.chars().nth(1).is_some() && !squeezed.contains(|c| ('ㄱ'..='ㅎ').contains(&c)) {
            scan.squeezed = (squeezed.clone(), letters(&squeezed));
        }
        scan.expression = Some(expression);
        Ok(scan)
    }

    // 숨김·임시·휴지통 항목을 설정에 따라 감춘다.
    fn visible(&self, flags: u8) -> bool {
        if flags & RECYCLED != 0 {
            self.options.show_recycle_bin
        } else if flags & TEMPORARY != 0 {
            self.options.show_temporary
        } else {
            self.options.show_hidden || flags & (HIDDEN | DOTTED) == 0
        }
    }

    // 검색어 전체가 이름에 그대로 있으면 앞에 둔다: 같음 > 앞부분 > 포함 > 그 밖(초성·경로·본문).
    fn phrase_rank(&self, record: &Record) -> u64 {
        if self.phrase.is_empty() {
            return 0;
        }
        let name = record.lower();
        let stem = name.rfind('.').unwrap_or(name.len());
        if let Some(at) = name.find(&self.phrase) {
            return if at > 0 { 2 } else { u64::from(![name.len(), stem].contains(&self.phrase.len())) };
        }
        let (squeezed, letters) = &self.squeezed;
        if squeezed.is_empty() || letters & !record.letters != 0 {
            return 3;
        }
        // ‘계약 검토’로 찾은 ‘계약_검토.docx’처럼 띄어쓰기와 구분 기호만 다르면 같은 이름으로 본다.
        let value = squeeze(name);
        match value.find(squeezed) {
            Some(0) => u64::from(![value.len(), squeeze(&name[..stem]).len()].contains(&squeezed.len())),
            Some(_) => 2,
            None => 3,
        }
    }

    // 검색어의 글자가 이름·경로에 모두 있는지 먼저 본다. 대부분의 항목은 여기서 걸러진다.
    fn possible(&self, part: &Part, record: &Record) -> bool {
        let path_letters = record.letters | part.table.folders[record.folder as usize].letters;
        self.letters.iter().any(|(name, path)| record.letters & name == *name && path_letters & path == *path)
    }

    // 항목 하나를 검사해 맞으면 순위를 돌려준다. buffer는 경로를 이어 붙일 때 다시 쓰는 글자칸이다.
    fn examine(&self, part: &Part, record: &Record, buffer: &mut String) -> Option<u64> {
        let folder = &part.table.folders[record.folder as usize];
        if part.scope.as_ref().is_some_and(|scope| !scope[record.folder as usize])
            || self.options.modified_after.is_some_and(|start| record.modified < start)
            || !self.visible(record.flags | folder.flags)
            || (self.options.category != "all" && !in_category(record.directory(), record.extension(), &self.options.category))
        {
            return None;
        }
        // 대소문자를 구분하거나 정규식이면 원래 글자로 비교한다.
        let exact = self.sensitive || self.regex.is_some();
        let original: String;
        let name = if exact {
            original = record.name.nfc().collect();
            original.as_str()
        } else {
            record.lower()
        };
        if self.needs_path {
            buffer.clear();
            if exact {
                buffer.extend(folder.path.nfc());
            } else {
                buffer.push_str(folder.lower());
            }
            if !buffer.is_empty() {
                buffer.push('/');
            }
            buffer.push_str(name);
        }
        let score = if let Some(regex) = &self.regex {
            (regex.is_match(name) || (self.options.full_path && regex.is_match(buffer))).then_some(0)?
        } else {
            let content = if self.needs_content && !record.directory() && !self.content.is_empty() { self.content.get(&part.table.id(record)).map(String::as_str) } else { None };
            self.expression.as_ref()?.matches(&Item {
                name,
                path: buffer,
                letters: record.letters,
                path_letters: record.letters | folder.letters,
                full_path: self.options.full_path,
                original: &record.name,
                directory: record.directory(),
                readonly: record.flags & READONLY != 0,
                hidden: record.flags & HIDDEN != 0,
                extension: record.extension(),
                size: record.size,
                modified: record.modified,
                created: record.created,
                accessed: record.accessed,
                content,
                search_content: self.options.search_content,
                file: &|| part.table.file(record),
            })?
        };
        let boost = part.boosts.get(&(record.folder, &*record.name)).copied().unwrap_or(0xffff);
        Some(self.phrase_rank(record) << 48 | (boost.min(0xffff) as u64) << 32 | score as u64)
    }
}

impl Index {
    // 색인한 항목 수
    pub fn len(&self) -> usize {
        self.tables.iter().map(|table| table.records.len()).sum()
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
    // 모든 항목을 차례로 펼친다.
    pub fn entries(&self) -> impl Iterator<Item = Entry> + '_ {
        self.tables.iter().flat_map(|table| table.records.iter().map(|record| table.entry(record)))
    }
    // 연결 폴더의 색인 표
    pub fn table(&self, root_id: &str) -> Option<&Table> {
        self.tables.iter().find(|table| table.root.id == root_id)
    }
    pub fn table_mut(&mut self, root_id: &str) -> Option<&mut Table> {
        self.tables.iter_mut().find(|table| table.root.id == root_id)
    }
    // 연결 폴더 정보를 넣는다. 없는 폴더는 빈 표로 더한다.
    pub fn set_roots(&mut self, roots: impl IntoIterator<Item = Root>) {
        for root in roots {
            match self.table_mut(&root.id) {
                Some(table) => table.root = root,
                None => self.tables.push(Table::new(root)),
            }
        }
    }
    // 항목 전체를 바꾼다. 연결 폴더 정보는 유지한다.
    pub fn replace(&mut self, entries: Vec<Entry>) {
        for table in &mut self.tables {
            *table = Table::new(std::mem::take(&mut table.root));
        }
        for entry in entries {
            if self.table(&entry.root_id).is_none() {
                self.tables.push(Table::new(Root { id: entry.root_id.clone(), name: entry.root_id.clone(), ..Default::default() }));
            }
            self.table_mut(&entry.root_id).unwrap().push(&entry);
        }
        for table in &mut self.tables {
            table.settle();
            table.root.count = table.records.len();
        }
    }
    // 지운 항목(id)과 새로 생기거나 바뀐 항목만 반영한다.
    pub fn update(&mut self, removed: &[String], entries: &[Entry]) {
        for table in &mut self.tables {
            let prefix = format!("{}:", table.root.id);
            let gone: Vec<&str> = removed.iter().filter_map(|id| id.strip_prefix(&prefix)).collect();
            let changed: Vec<Entry> = entries.iter().filter(|entry| entry.root_id == table.root.id).cloned().collect();
            if !gone.is_empty() || !changed.is_empty() {
                table.update(gone.into_iter(), &changed);
            }
        }
    }
    // 본문 색인을 바꾼다(항목 id → 소문자 본문).
    pub fn set_content(&mut self, content: HashMap<String, String>) {
        self.content = content;
    }
    // 본문 색인 일부를 고친다(지운 항목, 새로 뽑은 본문).
    pub fn update_content(&mut self, removed: &[String], added: Vec<(String, String)>) {
        for id in removed {
            self.content.remove(id);
        }
        self.content.extend(added);
    }
    // 본문 색인에 든 항목 수와 본문 글자 바이트 수
    pub fn content_size(&self) -> (usize, usize) {
        (self.content.len(), self.content.values().map(String::len).sum())
    }

    // 결과 위치를 색인 표와 항목으로 되돌린다.
    fn at(&self, hit: &Hit) -> (&Table, &Record) {
        let table = &self.tables[hit.table as usize];
        (table, &table.records[hit.record as usize])
    }

    // 폴더 경로와 이름 순서. 같은 순위의 결과가 늘 같은 순서로 나오게 한다.
    fn by_path(&self, first: &Hit, second: &Hit) -> Ordering {
        let ((a, x), (b, y)) = (self.at(first), self.at(second));
        a.root.id.cmp(&b.root.id).then_with(|| a.folders[x.folder as usize].path.cmp(&b.folders[y.folder as usize].path)).then_with(|| x.name.cmp(&y.name))
    }

    // 열 제목으로 고른 정렬. 폴더는 늘 파일보다 앞에 둔다.
    fn compare(&self, first: &Hit, second: &Hit, key: &str, descending: bool) -> Ordering {
        let ((a, x), (b, y)) = (self.at(first), self.at(second));
        let folders = (y.flags & DIRECTORY).cmp(&(x.flags & DIRECTORY));
        if folders != Ordering::Equal {
            return folders;
        }
        let parents = || logical_compare(a.folders[x.folder as usize].lower(), b.folders[y.folder as usize].lower());
        let names = || logical_compare(x.lower(), y.lower());
        let label = |table: &Table| normalize(&table.root.name);
        let absolute = |table: &Table| normalize(&table.root.absolute_path).replace('\\', "/");
        // 같은 연결 폴더끼리는 폴더 이름을 비교하지 않는다.
        let roots = |text: &dyn Fn(&Table) -> String| if first.table == second.table { Ordering::Equal } else { logical_compare(&text(a), &text(b)) };
        let order = match key {
            "name" => names(),
            "size" => x.size.cmp(&y.size),
            "modified" => x.modified.cmp(&y.modified),
            "created" => x.created.cmp(&y.created),
            "accessed" => x.accessed.cmp(&y.accessed),
            "attributes" => (x.flags & READONLY, x.flags & HIDDEN).cmp(&(y.flags & READONLY, y.flags & HIDDEN)),
            "extension" | "type" => logical_compare(x.extension(), y.extension()),
            "root" => roots(&label),
            "location" => roots(&label).then_with(parents),
            "fullPath" => roots(&absolute).then_with(parents).then_with(names),
            _ => Ordering::Equal,
        };
        (if descending { order.reverse() } else { order }).then_with(|| self.by_path(first, second))
    }

    // 다섯 검색 방식과 필터를 적용하고 시간 초과 여부를 명시한다.
    pub fn search(&self, options: &SearchOptions) -> Result<SearchResult, String> {
        self.corrected(options, |options| self.search_once(options, None, &|| false, Duration::from_millis(650), &self.content))
    }

    // 빠른 검색은 자주 고른 항목을 앞에 두고, 다음 글자를 입력하면 이전 요청을 중단한다.
    pub fn quick_search(&self, options: &SearchOptions, boosts: &HashMap<String, usize>, cancelled: &(dyn Fn() -> bool + Sync)) -> Result<SearchResult, String> {
        self.corrected(options, |options| self.search_once(options, Some(boosts), cancelled, Duration::from_millis(250), &self.content))
    }

    // 본문 조건(content:)을 Spotlight 결과처럼 따로 받은 본문 표로 검사하는 일반 검색
    pub fn search_with_content(&self, options: &SearchOptions, content: &HashMap<String, String>) -> Result<SearchResult, String> {
        self.search_once(options, None, &|| false, Duration::from_millis(650), content)
    }

    // 결과가 없으면 한/영 자판을 바꾼 검색어로 한 번 더 찾고, 찾았을 때만 그 결과를 쓴다.
    fn corrected(&self, options: &SearchOptions, find: impl Fn(&SearchOptions) -> Result<SearchResult, String>) -> Result<SearchResult, String> {
        let result = find(options)?;
        if result.total > 0 || result.partial || options.no_correct || !["normal", "initials", "fuzzy"].contains(&options.mode.as_str()) {
            return Ok(result);
        }
        let Some(query) = crate::keyboard::corrected_query(&options.query) else {
            return Ok(result);
        };
        match find(&SearchOptions { query: query.clone(), ..options.clone() }) {
            Ok(found) if found.total > 0 => Ok(SearchResult { corrected: Some(query), ..found }),
            _ => Ok(result),
        }
    }

    // 검색 본체. 항목을 나눠 여러 스레드로 훑고, 관련도(또는 고른 열) 순서로 한 쪽만 펼친다.
    fn search_once(
        &self,
        options: &SearchOptions,
        boosts: Option<&HashMap<String, usize>>,
        cancelled: &(dyn Fn() -> bool + Sync),
        limit_time: Duration,
        content: &HashMap<String, String>,
    ) -> Result<SearchResult, String> {
        let start = Instant::now();
        let deadline = start + limit_time;
        let scan = Scan::new(options, content)?;
        let parts = self.parts(options, boosts);
        let chunks: Vec<(&Part, usize)> = parts.iter().flat_map(|part| (0..part.table.records.len()).step_by(CHUNK).map(move |first| (part, first))).collect();
        let offset = if boosts.is_some() { 0 } else { options.offset.unwrap_or(0) };
        let end = offset.saturating_add(options.limit.unwrap_or(500).clamp(1, 1000));
        let sort = options.sort_by.as_deref().filter(|_| boosts.is_none());
        let order = |a: &Hit, b: &Hit| match sort {
            Some(key) => self.compare(a, b, key, options.descending),
            None => (a.rank, Reverse(a.modified)).cmp(&(b.rank, Reverse(b.modified))).then_with(|| self.by_path(a, b)),
        };
        // 앞에서부터 필요한 만큼만 남긴다. 수십만 건이 맞아도 메모리를 많이 쓰지 않는다.
        let keep = |hits: &mut Vec<Hit>| {
            if hits.len() > end {
                hits.select_nth_unstable_by(end, order);
                hits.truncate(end);
            }
        };
        let next = AtomicUsize::new(0);
        let (scanned, total) = (AtomicUsize::new(0), AtomicUsize::new(0));
        let (stopped, partial) = (AtomicBool::new(false), AtomicBool::new(false));
        // 남은 묶음을 하나씩 가져가며 훑는다.
        let work = || {
            let mut hits = vec![];
            let mut buffer = String::new();
            let (mut examined, mut found) = (0, 0);
            while let Some((part, first)) = chunks.get(next.fetch_add(1, Atomic::Relaxed)) {
                if cancelled() {
                    stopped.store(true, Atomic::Relaxed);
                    break;
                }
                let records = &part.table.records[*first..(first + CHUNK).min(part.table.records.len())];
                for (i, record) in records.iter().enumerate().filter(|(_, record)| scan.possible(part, record)) {
                    examined += 1;
                    if let Some(rank) = scan.examine(part, record, &mut buffer) {
                        found += 1;
                        hits.push(Hit { rank, modified: record.modified, table: part.number as u32, record: (first + i) as u32 });
                    }
                }
                if hits.len() > end + 4 * CHUNK {
                    keep(&mut hits);
                }
                // 묶음을 다 본 뒤에 시간을 확인한다. 먼저 확인하면 바쁜 PC에서 준비만 하다가 0건으로 끝난다.
                if Instant::now() > deadline && next.load(Atomic::Relaxed) < chunks.len() {
                    partial.store(true, Atomic::Relaxed);
                    break;
                }
            }
            scanned.fetch_add(examined, Atomic::Relaxed);
            total.fetch_add(found, Atomic::Relaxed);
            keep(&mut hits);
            hits
        };
        let threads = if chunks.len() * CHUNK <= PARALLEL { 1 } else { std::thread::available_parallelism().map_or(1, |n| n.get()).min(8) };
        let mut hits = std::thread::scope(|scope| {
            let others: Vec<_> = (1..threads).map(|_| scope.spawn(work)).collect();
            let mut hits = work();
            for other in others {
                hits.extend(other.join().unwrap_or_default());
            }
            hits
        });
        if stopped.into_inner() {
            return Err("검색 요청이 취소되었습니다.".into());
        }
        let total = total.into_inner();
        keep(&mut hits);
        hits.sort_unstable_by(order);
        hits.drain(..offset.min(hits.len()));
        let entries: Vec<Entry> = hits.iter().map(|hit| { let (table, record) = self.at(hit); table.entry(record) }).collect();
        Ok(SearchResult {
            snippets: snippets(&scan, &entries),
            entries,
            total,
            elapsed: start.elapsed().as_secs_f64() * 1000.0,
            partial: partial.into_inner(),
            scanned: scanned.into_inner(),
            corrected: None,
            content_source: None,
        })
    }

    // 검색할 연결 폴더마다 폴더 범위와 자주 고른 항목을 미리 찾아 둔다.
    fn parts<'a>(&'a self, options: &SearchOptions, boosts: Option<&'a HashMap<String, usize>>) -> Vec<Part<'a>> {
        self.tables
            .iter()
            .enumerate()
            .filter(|(_, table)| options.root_id.is_empty() || table.root.id == options.root_id)
            .map(|(number, table)| {
                let folder = options.folder.as_deref().filter(|folder| !folder.is_empty() && !options.root_id.is_empty());
                let boosts = boosts
                    .into_iter()
                    .flatten()
                    .filter_map(|(id, rank)| {
                        let (parent, name) = crate::table::split(id.strip_prefix(&table.root.id)?.strip_prefix(':')?);
                        Some(((table.folder_id(parent)?, name), *rank))
                    })
                    .collect();
                let scope = match folder {
                    Some(folder) => Some(table.inside(&[folder])),
                    None if options.root_id.is_empty() => self.own_folders(table),
                    None => None,
                };
                Part { number, table, scope, boosts }
            })
            .collect()
    }

    // 연결 폴더 안의 폴더를 또 연결하면 같은 파일이 두 표에 든다. 한 번만 나오게, 안쪽 표에도 있는 폴더를 뺀 나머지를 표시한다.
    // 겹친 연결 폴더가 없으면 None이다.
    fn own_folders(&self, table: &Table) -> Option<Vec<bool>> {
        let inner: Vec<(String, &Table)> = self
            .tables
            .iter()
            .filter_map(|other| Some((relative(&table.root, Path::new(&other.root.absolute_path))?, other)))
            .filter(|(path, other)| !path.is_empty() && !other.records.is_empty())
            .collect();
        let shared = |folder: &str| {
            inner.iter().any(|(path, other)| match folder.strip_prefix(path.as_str()) {
                Some("") => true,
                Some(rest) => rest.strip_prefix('/').is_some_and(|rest| other.folder_id(rest).is_some()),
                None => false,
            })
        };
        (!inner.is_empty()).then(|| table.folders.iter().map(|folder| !shared(&folder.path)).collect())
    }

    // 실제 경로에 해당하는 항목 id를 모두 찾는다(Spotlight 결과를 색인 항목에 맞출 때 쓴다). 연결 폴더가 겹치면 여러 개다.
    pub fn ids_for_path<'a>(&'a self, path: &'a Path) -> impl Iterator<Item = String> + 'a {
        self.tables.iter().filter_map(|table| Some(format!("{}:{}", table.root.id, relative(&table.root, path)?)))
    }
}

// 연결 폴더 안의 실제 경로를 상대 경로로 바꾼다. 밖의 경로면 None이다.
fn relative(root: &Root, path: &Path) -> Option<String> {
    Some(path.strip_prefix(&root.absolute_path).ok()?.to_string_lossy().replace('\\', "/"))
}

// 결과 가운데 본문이 일치한 항목마다 검색어가 나온 문장을 잘라 보여 준다.
fn snippets(scan: &Scan, entries: &[Entry]) -> HashMap<String, String> {
    let Some(expression) = scan.expression.as_ref().filter(|_| scan.needs_content) else {
        return HashMap::new();
    };
    // 한 글자는 본문에서 찾지 않는다.
    let words: Vec<Finder> = expression.content_words().into_iter().filter(|word| word.chars().nth(1).is_some()).map(Finder::new).collect();
    entries
        .iter()
        .filter_map(|entry| Some((entry.id.clone(), snippet(scan.content.get(&entry.id)?, &words)?)))
        .collect()
}

// 본문에서 처음 나온 검색어의 앞뒤를 잘라 낸다. 띄어쓰기 자리에서 자르고 잘린 쪽에 …를 붙인다.
fn snippet(text: &str, words: &[Finder]) -> Option<String> {
    let at = words.iter().filter_map(|word| word.find(text.as_bytes())).min()?;
    let from = text[..at].char_indices().rev().take(24).last().map_or(at, |(i, _)| i);
    let from = if from == 0 { 0 } else { text[from..at].find(' ').map_or(from, |space| from + space + 1) };
    let to = text[at..].char_indices().nth(90).map_or(text.len(), |(i, _)| at + i);
    Some(format!("{}{}{}", if from > 0 { "…" } else { "" }, &text[from..to], if to < text.len() { "…" } else { "" }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    // 이름만 다른 파일 여러 개로 색인을 만든다.
    fn index(count: usize) -> Index {
        let mut index = Index::default();
        index.replace((0..count).map(|i| serde_json::from_value(json!({"id":format!("r:보고 {i}.txt"),"rootId":"r","name":format!("보고 {i}.txt"),"path":format!("보고 {i}.txt"),"parent":"","kind":"file","extension":"txt","modified":1})).unwrap()).collect());
        index
    }

    // 바쁜 PC에서 시간이 이미 지났어도 맡은 묶음은 훑는다. 다 보지 못했을 때만 일부 결과라고 알린다.
    #[test]
    fn a_late_search_still_returns_results() {
        let options: SearchOptions = serde_json::from_value(json!({"query":"보고"})).unwrap();
        for (count, partial) in [(300, false), (CHUNK, false), (PARALLEL * 4, true)] {
            let result = index(count).search_once(&options, None, &|| false, Duration::ZERO, &HashMap::new()).unwrap();
            assert_eq!(result.partial, partial, "{count}개");
            assert!(result.total >= count.min(CHUNK), "{count}개 중 {}개", result.total);
        }
    }
}
