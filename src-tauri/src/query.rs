use crate::{
    search::{fuzzy, normalize},
    table::letters,
};
use chrono::{Local, NaiveDate, TimeZone};
use memchr::memmem::Finder;
use regex::{Regex, RegexBuilder};

// 검색식을 AND, OR, 제외 조건과 메타데이터 조건으로 표현한다.
pub enum Query {
    And(Vec<Query>),
    Or(Vec<Query>),
    Not(Box<Query>),
    Text {
        text: String,
        // 이름과 경로에서 text를 찾는 비교기. 항목마다 부르므로 미리 만들어 둔다.
        finder: Finder<'static>,
        // 대소문자를 구분하는 검색에서도 쓰는 소문자 검색어(글자 표시·순위·본문)
        folded: String,
        // 문서 번호처럼 숫자가 든 영문 검색어에서 구분 기호를 뺀 값(ABC-123 → abc123)
        compact: Option<String>,
        pattern: Option<Regex>,
        // 정규식을 돌리기 전에 값에 하나라도 들어 있어야 하는 글자(비어 있으면 검사 생략)
        hint: Vec<String>,
        // 본문에서도 찾을 때 쓰는 비교기. 한 글자는 너무 많이 맞으므로 본문에서 찾지 않는다.
        body: Option<Finder<'static>>,
        // 맞는 이름이나 경로에 꼭 있어야 하는 글자의 표시(오타 허용 검색은 0)
        letters: u64,
        path: bool,
        mode: String,
    },
    Extension(Vec<String>),
    Kind(&'static str),
    // kind:문서 처럼 파일 종류 묶음(document·image·code·audio·archive·folder)
    Category(&'static str),
    // attrib:r(읽기 전용)·attrib:h(숨김) 속성 조건
    Attributes { readonly: bool, hidden: bool },
    // tag:업무 처럼 macOS Finder 태그 조건
    Tag(String),
    // content:키워드 처럼 본문 색인 조건. 수백 MB를 훑을 수 있어 빠른 비교기를 함께 둔다.
    Content(String, Finder<'static>),
    Number {
        field: &'static str,
        low: u64,
        high: u64,
    },
}

// 이름 일치보다 뒤에 두는 일치의 점수
const BY_PATTERN: usize = 4;
const BY_ACRONYM: usize = 6;
const BY_PATH: usize = 16;
const BY_CONTENT: usize = 32;

// 조건식을 검사할 항목 하나의 값이다. 시각은 0이면 모르는 값이다.
#[derive(Clone, Copy)]
pub struct Item<'a> {
    // 비교할 이름과 경로. 대소문자를 구분하지 않으면 소문자다. 경로는 필요할 때만 채운다.
    pub name: &'a str,
    pub path: &'a str,
    // 이름과 경로에 든 글자의 표시. 검색어의 글자가 없으면 비교하지 않는다.
    pub letters: u64,
    pub path_letters: u64,
    // 이름뿐 아니라 경로에서도 찾는다.
    pub full_path: bool,
    // 영문 약어를 만들 원래 이름
    pub original: &'a str,
    pub directory: bool,
    pub readonly: bool,
    pub hidden: bool,
    pub extension: &'a str,
    pub size: u64,
    pub modified: u64,
    pub created: u64,
    pub accessed: u64,
    // 본문 색인에 있는 이 항목의 본문(소문자)
    pub content: Option<&'a str>,
    // 이름에 없는 검색어를 본문에서도 찾는다.
    pub search_content: bool,
    // Finder 태그를 읽을 실제 파일 경로
    pub file: &'a dyn Fn() -> std::path::PathBuf,
}

// 따옴표와 연산자를 구별한 검색 토큰이다.
#[derive(Debug, PartialEq)]
enum Token {
    Word(String),
    Or,
    Not,
    Open,
    Close,
}

// 따옴표 안의 공백과 연산자는 파일명 그대로 보존한다.
fn tokenize(input: &str) -> Result<Vec<Token>, String> {
    let mut tokens = vec![];
    let mut word = String::new();
    let mut quoted = false;
    for c in input.chars() {
        if c == '"' {
            quoted = !quoted;
            continue;
        }
        if quoted {
            word.push(c);
            continue;
        }
        let comparison = matches!(c, '<' | '>')
            && ["size:", "dm:", "date-modified:", "dc:", "date-created:", "da:", "date-accessed:"].contains(&word.to_lowercase().as_str());
        if comparison {
            word.push(c);
            continue;
        }
        if c.is_whitespace() || matches!(c, '|' | '<' | '>') || (c == '!' && word.is_empty()) {
            if !word.is_empty() {
                tokens.push(Token::Word(std::mem::take(&mut word)));
            }
            match c {
                '|' => tokens.push(Token::Or),
                '!' => tokens.push(Token::Not),
                '<' => tokens.push(Token::Open),
                '>' => tokens.push(Token::Close),
                _ => (),
            }
        } else {
            word.push(c);
        }
    }
    if quoted {
        return Err("검색어의 따옴표를 닫아 주세요.".into());
    }
    if !word.is_empty() {
        tokens.push(Token::Word(word));
    }
    Ok(tokens)
}

// 검색 토큰의 우선순위와 중첩 깊이를 관리한다.
struct Parser {
    tokens: Vec<Token>,
    cursor: usize,
    mode: String,
    sensitive: bool,
}
impl Parser {
    // Everything 기본 순서에 맞춰 OR를 AND보다 먼저 묶는다.
    fn and(&mut self, depth: usize) -> Result<Query, String> {
        if depth > 32 {
            return Err("검색 그룹은 32단계까지 사용할 수 있습니다.".into());
        }
        let mut items = vec![];
        while self.cursor < self.tokens.len() && self.tokens[self.cursor] != Token::Close {
            let mut alternatives = vec![self.atom(depth + 1)?];
            while self.tokens.get(self.cursor) == Some(&Token::Or) {
                self.cursor += 1;
                alternatives.push(self.atom(depth + 1)?);
            }
            items.push(if alternatives.len() == 1 {
                alternatives.remove(0)
            } else {
                Query::Or(alternatives)
            });
        }
        Ok(Query::And(items))
    }
    // 단일 조건 또는 제외·그룹 조건을 읽는다.
    fn atom(&mut self, depth: usize) -> Result<Query, String> {
        if depth > 32 {
            return Err("검색 그룹이 너무 깊습니다.".into());
        }
        let token = self
            .tokens
            .get(self.cursor)
            .ok_or("연산자 다음에 검색 조건을 입력해 주세요.")?;
        self.cursor += 1;
        match token {
            Token::Not => Ok(Query::Not(Box::new(self.atom(depth + 1)?))),
            Token::Open => {
                if self.tokens.get(self.cursor) == Some(&Token::Close) {
                    return Err("빈 검색 그룹은 사용할 수 없습니다.".into());
                }
                let query = self.and(depth + 1)?;
                if self.tokens.get(self.cursor) != Some(&Token::Close) {
                    return Err("검색 그룹의 >를 닫아 주세요.".into());
                }
                self.cursor += 1;
                Ok(query)
            }
            Token::Word(word) => term(word, &self.mode, self.sensitive),
            _ => Err("검색 연산자 위치를 확인해 주세요.".into()),
        }
    }
}

// 크기 단위를 바이트로 바꾸고 잘못된 조건을 거절한다.
fn bytes(input: &str) -> Result<u64, String> {
    let value = input.to_lowercase();
    let at = value
        .find(|c: char| !(c.is_ascii_digit() || c == '.'))
        .unwrap_or(value.len());
    let number: f64 = value[..at]
        .parse()
        .map_err(|_| "크기를 size:>10mb 형식으로 입력해 주세요.")?;
    let unit = match &value[at..] {
        "" | "b" => 1.0,
        "k" | "kb" | "kib" => 1024.0,
        "m" | "mb" | "mib" => 1024_f64.powi(2),
        "g" | "gb" | "gib" => 1024_f64.powi(3),
        "t" | "tb" | "tib" => 1024_f64.powi(4),
        _ => return Err("크기 단위는 B, KB, MB, GB, TB를 지원합니다.".into()),
    };
    if !number.is_finite() || number < 0.0 || number * unit >= u64::MAX as f64 {
        return Err("크기가 허용 범위를 벗어났습니다.".into());
    }
    Ok((number * unit) as u64)
}

// 현지 날짜의 시작과 다음 날 시작을 밀리초로 계산한다.
fn date(input: &str) -> Result<(u64, u64), String> {
    let today = Local::now().date_naive();
    let mut last = None;
    let lower = input.to_lowercase();
    let day = match lower.as_str() {
        "today" | "오늘" => today,
        "yesterday" | "어제" => today.pred_opt().ok_or("날짜 범위 오류")?,
        // 7d·7일: 오늘까지 최근 7일
        _ if lower.strip_suffix('d').or(lower.strip_suffix('일')).is_some_and(|days| !days.is_empty() && days.len() <= 4 && days.bytes().all(|b| b.is_ascii_digit())) => {
            let days: u64 = lower.trim_end_matches(['d', '일']).parse().unwrap_or(1);
            last = Some(today);
            today.checked_sub_days(chrono::Days::new(days.max(1) - 1)).ok_or("날짜 범위 오류")?
        }
        _ => NaiveDate::parse_from_str(input, "%Y-%m-%d")
            .map_err(|_| "날짜는 dm:2026-10-23, dm:today, dm:7d(최근 7일) 형식으로 입력해 주세요(dc: 만든 날짜, da: 접근일도 같음).")?,
    };
    let next = last.unwrap_or(day).succ_opt().ok_or("날짜 범위 오류")?;
    let start = Local
        .from_local_datetime(&day.and_hms_opt(0, 0, 0).unwrap())
        .earliest()
        .ok_or("현지 날짜를 해석할 수 없습니다.")?
        .timestamp_millis();
    let end = Local
        .from_local_datetime(&next.and_hms_opt(0, 0, 0).unwrap())
        .earliest()
        .ok_or("현지 날짜를 해석할 수 없습니다.")?
        .timestamp_millis();
    if start < 0 {
        return Err("1970년 이후 날짜를 입력해 주세요.".into());
    }
    Ok((start as u64, end as u64 - 1))
}

// 비교 연산자 또는 양 끝을 포함하는 범위를 메타데이터 조건으로 만든다.
fn number(field: &'static str, input: &str) -> Result<Query, String> {
    // 속성 종류에 따라 값의 최소·최대 범위를 읽는다.
    let parse = |value: &str| -> Result<(u64, u64), String> {
        if field == "size" {
            let value = bytes(value)?;
            Ok((value, value))
        } else {
            date(value)
        }
    };
    let (low, high) = if let Some((from, to)) = input.split_once("..") {
        (parse(from)?.0, parse(to)?.1)
    } else {
        let (operator, value) = [">=", "<=", ">", "<", "="]
            .iter()
            .find_map(|op| input.strip_prefix(op).map(|value| (*op, value)))
            .unwrap_or(("=", input));
        let (start, end) = parse(value)?;
        match operator {
            ">=" => (start, u64::MAX),
            ">" => (end.checked_add(1).ok_or("비교 범위 오류")?, u64::MAX),
            "<=" => (0, end),
            "<" => (0, start.checked_sub(1).ok_or("비교 범위 오류")?),
            _ => (start, end),
        }
    };
    if low > high {
        return Err("범위의 시작은 끝보다 작아야 합니다.".into());
    }
    Ok(Query::Number { field, low, high })
}

// 파일명·확장자·종류·경로·크기·수정일 조건을 미리 컴파일한다.
fn term(word: &str, mode: &str, sensitive: bool) -> Result<Query, String> {
    let lower = word.to_lowercase();
    if lower.starts_with("ext:") {
        let values: Vec<String> = word[4..]
            .split([',', ';'])
            .map(|s| normalize(s.trim_start_matches('.')))
            .filter(|s| !s.is_empty())
            .collect();
        if values.is_empty() {
            return Err("ext:pdf 처럼 확장자를 입력해 주세요.".into());
        }
        return Ok(Query::Extension(values));
    }
    for (prefix, field) in [
        ("size:", "size"),
        ("dm:", "modified"),
        ("date-modified:", "modified"),
        ("dc:", "created"),
        ("date-created:", "created"),
        ("da:", "accessed"),
        ("date-accessed:", "accessed"),
    ] {
        if lower.starts_with(prefix) {
            return number(field, &word[prefix.len()..]);
        }
    }
    if let Some(value) = lower.strip_prefix("kind:") {
        let category = match value {
            "문서" | "document" | "doc" => "document",
            "이미지" | "사진" | "image" | "picture" => "image",
            "코드" | "code" => "code",
            "오디오" | "동영상" | "음악" | "audio" | "video" | "media" => "audio",
            "압축" | "archive" | "zip" => "archive",
            "폴더" | "folder" => "folder",
            _ => return Err("kind:는 문서·이미지·코드·동영상·압축·폴더 중 하나를 입력해 주세요.".into()),
        };
        return Ok(Query::Category(category));
    }
    if let Some(value) = lower.strip_prefix("attrib:") {
        if value.is_empty() || !value.chars().all(|c| matches!(c, 'r' | 'h')) {
            return Err("attrib:r(읽기 전용)·attrib:h(숨김)·attrib:rh 형식으로 입력해 주세요.".into());
        }
        return Ok(Query::Attributes { readonly: value.contains('r'), hidden: value.contains('h') });
    }
    if let Some(value) = lower.strip_prefix("tag:") {
        if value.is_empty() {
            return Err("tag: 다음에 Finder 태그 이름을 입력해 주세요.".into());
        }
        return Ok(Query::Tag(normalize(&word[4..])));
    }
    if let Some(value) = lower.strip_prefix("content:") {
        if value.chars().count() < 2 {
            return Err("content: 다음에 두 글자 이상 입력해 주세요.".into());
        }
        let text = normalize(&word[8..]);
        let finder = Finder::new(&text).into_owned();
        return Ok(Query::Content(text, finder));
    }
    for (prefix, kind) in [("file:", "file"), ("folder:", "directory")] {
        if lower.starts_with(prefix) {
            let rest = &word[prefix.len()..];
            return if rest.is_empty() {
                Ok(Query::Kind(kind))
            } else {
                Ok(Query::And(vec![
                    Query::Kind(kind),
                    term(rest, mode, sensitive)?,
                ]))
            };
        }
    }
    let path = lower.starts_with("path:") || word.contains(['/', '\\']);
    let word = if lower.starts_with("path:") {
        &word[5..]
    } else {
        word
    };
    if word.is_empty() {
        return Err("path: 다음에 경로를 입력해 주세요.".into());
    }
    let folded = normalize(word).replace('\\', "/");
    let text = if sensitive { word.replace('\\', "/") } else { folded.clone() };
    let pattern = if mode == "initials" {
        crate::search::initial_pattern(&text)?
    } else if mode == "wildcard" || (mode == "normal" && text.contains(['*', '?'])) {
        let pattern: String = text
            .chars()
            .map(|c| match c {
                '*' => ".*".into(),
                '?' => ".".into(),
                _ => regex::escape(&c.to_string()),
            })
            .collect();
        Some(
            RegexBuilder::new(&format!("(?s)^{pattern}$"))
                .case_insensitive(!sensitive)
                .size_limit(4_000_000)
                .build()
                .map_err(|e| e.to_string())?,
        )
    } else {
        None
    };
    let hint = if mode == "initials" {
        crate::search::initial_hint(&text)
    } else {
        vec![]
    };
    // 문서 번호는 하이픈·밑줄·점을 빼거나 다르게 입력해도 찾는다.
    let compact = (mode == "initials" && !path && text.is_ascii() && text.bytes().any(|b| b.is_ascii_digit()) && !text.contains(['*', '?']))
        .then(|| squeeze(&text))
        .filter(|compact| compact.len() >= 4);
    let body = (!path && folded.chars().count() >= 2).then(|| Finder::new(&folded).into_owned());
    // 한글 검색어는 띄어쓰기를 무시하고, 와일드카드는 어떤 글자든 될 수 있다.
    let split = if mode == "initials" { crate::search::split_consonants(&folded) } else { folded.clone() };
    let needed: String = split.chars().filter(|c| !c.is_whitespace() && !matches!(c, '*' | '?')).collect();
    let letters = if mode == "fuzzy" { 0 } else { letters(compact.as_deref().unwrap_or(&needed)) };
    Ok(Query::Text {
        finder: Finder::new(&text).into_owned(),
        text,
        folded,
        compact,
        pattern,
        hint,
        body,
        letters,
        path,
        mode: mode.into(),
    })
}

impl Query {
    // 정규식 이외의 검색 입력을 검증하고 조건식으로 바꾼다.
    pub fn parse(input: &str, mode: &str, sensitive: bool) -> Result<Self, String> {
        let mut parser = Parser {
            tokens: tokenize(input)?,
            cursor: 0,
            mode: mode.into(),
            sensitive,
        };
        let query = parser.and(0)?;
        if parser.cursor != parser.tokens.len() {
            return Err("검색 그룹의 < > 개수를 확인해 주세요.".into());
        }
        Ok(query)
    }
    // 본문 조건(content:)의 검색어들
    pub fn content_terms(&self) -> Vec<&str> {
        match self {
            Query::And(items) | Query::Or(items) => items.iter().flat_map(Query::content_terms).collect(),
            Query::Not(query) => query.content_terms(),
            Query::Content(text, _) => vec![text.as_str()],
            _ => vec![],
        }
    }
    // 본문 조건(content:)이 들어 있는지 확인한다.
    pub fn uses_content(&self) -> bool {
        match self {
            Query::And(items) | Query::Or(items) => items.iter().any(Query::uses_content),
            Query::Not(query) => query.uses_content(),
            Query::Content(..) => true,
            _ => false,
        }
    }
    // path: 조건이나 슬래시가 든 검색어처럼 경로가 있어야 판단할 수 있는지 확인한다.
    pub fn uses_path(&self) -> bool {
        match self {
            Query::And(items) | Query::Or(items) => items.iter().any(Query::uses_path),
            Query::Not(query) => query.uses_path(),
            Query::Text { path, .. } => *path,
            _ => false,
        }
    }
    // 반드시 맞아야 하는 이름 검색어를 입력한 순서대로 모은다(OR·제외 조건은 뺀다).
    pub fn words(&self) -> Vec<&str> {
        match self {
            Query::And(items) => items.iter().flat_map(Query::words).collect(),
            Query::Text { folded, path: false, .. } => vec![folded.as_str()],
            _ => vec![],
        }
    }
    // 본문에서 찾을 수 있는 검색어를 모두 모은다(일치한 문장을 보여 줄 때 쓴다).
    pub fn content_words(&self) -> Vec<&str> {
        match self {
            Query::And(items) | Query::Or(items) => items.iter().flat_map(Query::content_words).collect(),
            Query::Content(text, _) | Query::Text { folded: text, path: false, .. } => vec![text.as_str()],
            _ => vec![],
        }
    }
    // 일치하는 항목에 꼭 있어야 하는 글자를 (이름에 있어야 하는 글자, 경로까지 합쳐 있어야 하는 글자)로 구한다.
    // OR 조건은 갈래마다 하나씩 돌려주고, 그 가운데 하나만 맞으면 된다.
    pub fn letters(&self, full_path: bool) -> Vec<(u64, u64)> {
        // 갈래가 너무 많으면 모든 갈래에 공통인 글자만 남긴다.
        let limit = |choices: Vec<(u64, u64)>| {
            if choices.len() <= 16 { choices } else { choices.into_iter().reduce(|a, b| (a.0 & b.0, a.1 & b.1)).into_iter().collect() }
        };
        match self {
            Query::And(items) => items.iter().map(|q| q.letters(full_path)).fold(vec![(0, 0)], |all, next| {
                limit(all.iter().flat_map(|a| next.iter().map(move |b| (a.0 | b.0, a.1 | b.1))).collect())
            }),
            Query::Or(items) => limit(items.iter().flat_map(|q| q.letters(full_path)).collect()),
            Query::Text { letters, path, .. } => vec![(if *path || full_path { 0 } else { *letters }, *letters)],
            _ => vec![(0, 0)],
        }
    }
    // 항목에 조건식을 적용한다. 맞으면 점수를 돌려준다(0: 이름과 같음, 클수록 덜 맞음).
    pub fn matches(&self, item: &Item) -> Option<usize> {
        match self {
            Query::And(items) => items.iter().try_fold(0, |sum, q| q.matches(item).map(|score| sum + score)),
            Query::Or(items) => items.iter().filter_map(|q| q.matches(item)).min(),
            Query::Not(query) => query.matches(item).is_none().then_some(0),
            Query::Extension(exts) => (!item.directory && exts.iter().any(|ext| ext == item.extension)).then_some(0),
            Query::Kind(kind) => ((*kind == "directory") == item.directory).then_some(0),
            Query::Category(group) => crate::search::in_category(item.directory, item.extension, group).then_some(0),
            Query::Attributes { readonly, hidden } => ((!readonly || item.readonly) && (!hidden || item.hidden)).then_some(0),
            Query::Tag(tag) => crate::tags::finder_tags(&(item.file)())
                .iter()
                .any(|name| normalize(name).contains(tag.as_str()))
                .then_some(0),
            Query::Content(_, finder) => finder.find(item.content?.as_bytes()).map(|_| 0),
            Query::Number { field, low, high } => {
                let number = match *field {
                    "size" if item.directory => return None,
                    "size" => item.size,
                    "created" if item.created > 0 => item.created,
                    "accessed" if item.accessed > 0 => item.accessed,
                    "created" | "accessed" => return None,
                    _ => item.modified,
                };
                (*low <= number && number <= *high).then_some(0)
            }
            Query::Text { body, letters, path, .. } => {
                let within = |found: u64| letters & !found == 0;
                let name = if *path || !within(item.letters) { None } else { self.score(item.name, Some(item.original)) };
                name.or_else(|| ((*path || item.full_path) && within(item.path_letters)).then(|| self.score(item.path, None)).flatten().map(|score| score + BY_PATH))
                    .or_else(|| if item.search_content { body.as_ref()?.find(item.content?.as_bytes()).map(|_| BY_CONTENT) } else { None })
            }
        }
    }
    // 검색어 하나가 값에 얼마나 잘 맞는지 구한다. original은 약어를 만들 원래 이름이고, 경로를 볼 때는 없다.
    fn score(&self, value: &str, original: Option<&str>) -> Option<usize> {
        let Query::Text { text, finder, compact, pattern, hint, mode, .. } = self else { return None };
        // 와일드카드는 값 전체와 맞아야 하므로 포함 여부로 판단하지 않는다.
        let anchored = mode == "wildcard" || text.contains(['*', '?']);
        if !anchored {
            if let Some(at) = finder.find(value.as_bytes()) {
                return Some(if at > 0 { 2 } else { usize::from(value.len() != text.len()) });
            }
        }
        if let Some(pattern) = pattern {
            // 정규식보다 훨씬 싼 포함 검사로 대부분의 항목을 먼저 거른다.
            if !hint.is_empty() && !hint.iter().any(|piece| value.contains(piece.as_str())) {
                return None;
            }
            return pattern.is_match(value).then_some(BY_PATTERN);
        }
        match mode.as_str() {
            "fuzzy" => fuzzy(text, value).map(|distance| BY_PATTERN + distance),
            "initials" => {
                let original = original?;
                if compact.as_ref().is_some_and(|compact| squeeze(value).contains(compact.as_str())) {
                    return Some(3);
                }
                // 영문 약어(mbr → MyBigReport)도 찾되 이름 일치보다 뒤에 둔다. 다른 글자가 나오면 바로 그만 본다.
                let mut short = crate::search::acronym(original);
                (crate::search::acronym_query(text) && text.chars().all(|c| short.next() == Some(c))).then_some(BY_ACRONYM)
            }
            _ => None,
        }
    }
}

// 이름에서 공백과 구분 기호를 뺀다.
pub(crate) fn squeeze(value: &str) -> String {
    value.chars().filter(|c| !crate::search::is_separator(*c)).collect()
}
