// 업무 문서 읽기: 한글·워드·엑셀·파워포인트에서 글과 표, 첫 장 그림을 뽑는다.
// 미리보기와 본문 검색이 함께 쓴다. 확장자가 아니라 파일 내용으로 형식을 알아본다.
use crate::{
    model::Location,
    ole::{u16_at, utf16, Ole, SIGNATURE},
    store::Engine,
};
use base64::{engine::general_purpose::STANDARD, Engine as _};
use serde::Serialize;
use serde_json::{json, Value};
use std::{
    cell::Cell,
    collections::{BTreeMap, HashSet},
    io::Read,
    path::Path,
};

// 압축을 푼 뒤에도 이 크기까지만 읽어 압축 폭탄과 지나치게 큰 문서를 막는다.
pub const PART: u64 = 32 * 1024 * 1024;
// 문서 하나에서 압축을 풀 바이트의 합과 살펴볼 기록의 수, 표 안에 표가 겹치는 깊이. 일부러 꾸민 파일에서 멈추지 않게 한다.
pub const UNPACKED: u64 = 1024 * 1024 * 1024;
const MAX_STEPS: usize = 20_000_000;
const MAX_TABLES: usize = 64;
// 표에서 읽는 최대 칸 수
const MAX_COLUMNS: usize = 60;
// 미리보기에 보낼 최대 글자 바이트와 표 하나의 최대 줄 수
const PREVIEW_TEXT: usize = 256 * 1024;
const PREVIEW_ROWS: usize = 300;

const PASSWORD: &str = "암호가 걸린 문서라 내용을 보여 줄 수 없습니다. 기본 앱에서 열어 암호를 입력해 주세요.";
const SECURED: &str = "문서 보안 프로그램으로 잠긴 파일로 보입니다. 회사 보안 프로그램에서 해제하거나 기본 앱으로 열어 주세요.";
const DAMAGED: &str = "손상되었거나 아직 읽지 못하는 형식입니다. 기본 앱으로 열어 확인해 주세요.";
const UNKNOWN: &str = "앱 안에서 볼 수 없는 형식입니다. 기본 앱으로 열어 주세요.";

thread_local! {
    // 이 스레드가 문서를 읽는 중인지
    static READING: Cell<bool> = const { Cell::new(false) };
}

// 문서를 읽다가 예상하지 못한 내용에 걸려 멈춰도(panic) 그 문서만 읽지 못한 것으로 하고 앱은 계속 쓴다.
pub fn guarded<T>(work: impl FnOnce() -> T) -> Result<T, String> {
    READING.set(true);
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(work));
    READING.set(false);
    result.map_err(|_| DAMAGED.into())
}

// 문서를 읽는 중이 아닐 때 난 오류(panic)는 잘못된 상태로 계속 돌지 않게 앱을 끝낸다.
pub fn stop_on_other_panics() {
    let report = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        report(info);
        if !READING.get() {
            std::process::abort();
        }
    }));
}

// 문서 조각: 제목(시트·슬라이드 이름), 글, 표
#[derive(Serialize, Debug, Clone, PartialEq)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Block {
    Title { text: String },
    Text { text: String },
    Table { rows: Vec<Vec<String>> },
}

// 읽은 문서. 읽지 못한 이유는 notice에 담는다.
#[derive(Default)]
pub struct Document {
    pub blocks: Vec<Block>,
    pub image: Option<Vec<u8>>,
    pub notice: Option<String>,
    pub truncated: bool,
}

// 글과 표를 순서대로 모은다. 정한 양을 넘으면 더 읽지 않는다.
pub struct Writer {
    blocks: Vec<Block>,
    text: String,
    pub left: usize,
    // 표 하나에 담을 최대 줄 수
    rows: usize,
    steps: usize,
    pub full: bool,
}

impl Writer {
    pub fn new(limit: usize, rows: usize) -> Self {
        Self { blocks: vec![], text: String::new(), left: limit, rows, steps: 0, full: false }
    }

    // 기록 하나를 살펴볼 때마다 센다. 같은 자리를 수없이 가리키는 파일이면 멈추라고 표시한다.
    pub fn step(&mut self) {
        self.steps += 1;
        self.full |= self.steps > MAX_STEPS;
    }

    // 남은 양을 줄인다. 다 쓰면 멈추라고 표시한다.
    fn spend(&mut self, bytes: usize) {
        self.full |= bytes >= self.left;
        self.left = self.left.saturating_sub(bytes);
    }

    // 글을 이어 붙인다.
    pub fn text(&mut self, text: &str) {
        if !self.full {
            self.text.push_str(text);
            self.spend(text.len());
        }
    }

    // 모아 둔 글을 조각 하나로 끝낸다. 빈 줄은 하나만 남긴다.
    pub fn end_text(&mut self) {
        let mut out = String::with_capacity(self.text.len());
        for line in self.text.split('\n').map(|line| line.trim_end_matches(['\r', ' ', '\t'])) {
            if !line.is_empty() || !out.ends_with("\n\n") && !out.is_empty() {
                out.push_str(line);
                out.push('\n');
            }
        }
        self.text.clear();
        if !out.trim().is_empty() {
            self.blocks.push(Block::Text { text: out.trim_end().to_owned() });
        }
    }

    pub fn title(&mut self, text: &str) {
        self.end_text();
        if !self.full {
            self.spend(text.len());
            self.blocks.push(Block::Title { text: text.to_owned() });
        }
    }

    // 표를 넣는다. 칸이 하나뿐인 표는 테두리 상자이므로 글로 둔다.
    pub fn table(&mut self, table: Table) {
        let rows = table.rows(self);
        if self.full && rows.is_empty() {
            return;
        }
        self.spend(rows.iter().flatten().map(|cell| cell.len() + 1).sum());
        match rows.as_slice() {
            [] => {}
            [row] if row.len() == 1 => {
                self.text.push_str(&row[0]);
                self.text.push('\n');
            }
            _ => {
                self.end_text();
                self.blocks.push(Block::Table { rows });
            }
        }
    }

    pub fn finish(mut self) -> Document {
        self.end_text();
        Document { blocks: self.blocks, truncated: self.full, ..Default::default() }
    }
}

// 읽고 있는 표. 합쳐진 칸 때문에 비는 자리는 빈칸으로 채운다.
#[derive(Default)]
pub struct Table {
    pub cells: BTreeMap<(usize, usize), String>,
}

impl Table {
    // 칸 번호로 모은 값을 줄마다 늘어놓는다. 비어 있는 앞 칸은 빼고, 떨어진 줄 사이에는 빈 줄 하나만 둔다.
    fn rows(self, out: &mut Writer) -> Vec<Vec<String>> {
        let used: Vec<usize> = self.cells.iter().filter(|(_, text)| !text.trim().is_empty()).map(|((_, column), _)| *column).collect();
        let first = used.iter().min().copied().unwrap_or(0);
        let columns = used.iter().max().map_or(0, |last| last + 1 - first).min(MAX_COLUMNS);
        let mut rows: Vec<Vec<String>> = vec![];
        let mut last = None;
        for ((row, column), text) in self.cells {
            if last != Some(row) {
                if rows.len() >= out.rows {
                    out.full = true;
                    break;
                }
                if last.is_some_and(|last| row > last + 1) {
                    rows.push(vec![String::new(); columns]);
                }
                rows.push(vec![String::new(); columns]);
                last = Some(row);
            }
            if let Some(cell) = column.checked_sub(first).and_then(|column| rows.last_mut()?.get_mut(column)) {
                *cell = text.trim().to_owned();
            }
        }
        while rows.last().is_some_and(|row| row.iter().all(String::is_empty)) {
            rows.pop();
        }
        rows
    }
}

// XML 문자 참조(&amp; &#44228; 등)를 풀어 덧붙인다.
pub fn entities(text: &str, out: &mut String) {
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        let tail = &rest[at..];
        let Some(end) = tail.bytes().take(11).position(|byte| byte == b';') else {
            out.push('&');
            rest = &tail[1..];
            continue;
        };
        let name = &tail[1..end];
        let value = match name {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            "nbsp" => Some(' '),
            _ if name.starts_with("#x") => u32::from_str_radix(&name[2..], 16).ok().and_then(char::from_u32),
            _ if name.starts_with('#') => name[1..].parse().ok().and_then(char::from_u32),
            _ => None,
        };
        match value {
            Some(c) => out.push(c),
            None => out.push_str(&tail[..=end]),
        }
        rest = &tail[end + 1..];
    }
    out.push_str(rest);
}

// XML을 앞에서부터 훑으며 태그마다 (이름, 속성, 여는 태그인지, 바로 닫히는지, 태그 앞의 글자)를 넘긴다.
// 이름은 w:p → p처럼 접두어를 뗀다. false를 돌려주면 멈춘다.
fn tags(xml: &str, mut each: impl FnMut(&str, &str, bool, bool, &str) -> bool) {
    let mut rest = xml;
    while let Some(start) = rest.find('<') {
        let before = &rest[..start];
        let tail = &rest[start + 1..];
        // 주석과 CDATA는 끝 표시가 다르다.
        let end = if tail.starts_with("!--") { tail.find("-->").map(|n| n + 2) } else { tail.find('>') };
        let Some(end) = end else { break };
        let tag = &tail[..end];
        rest = &tail[end + 1..];
        let open = !tag.starts_with('/');
        let body = tag.trim_start_matches('/');
        let single = body.ends_with('/');
        let body = body.trim_end_matches('/');
        let (name, attributes) = body.split_once(|c: char| c.is_whitespace()).unwrap_or((body, ""));
        if !each(name.rsplit(':').next().unwrap_or(name), attributes, open, single, before) {
            return;
        }
    }
}

// 태그의 속성 값 하나를 찾는다. r:id처럼 접두어가 있어도 이름만 맞으면 된다.
fn attribute<'a>(attributes: &'a str, name: &str) -> Option<&'a str> {
    let mut rest = attributes;
    loop {
        let at = rest.find('=')?;
        let key = rest[..at].trim().rsplit(|c: char| c == ':' || c.is_whitespace()).next()?;
        let value = rest[at + 1..].trim_start();
        let quote = value.chars().next().filter(|c| matches!(c, '"' | '\''))?;
        let end = value[1..].find(quote)? + 1;
        if key == name {
            return Some(&value[1..end]);
        }
        rest = &value[end + 1..];
    }
}

// 속성 값을 숫자로 읽는다. 터무니없이 큰 값은 없는 것으로 본다.
fn number(attributes: &str, name: &str) -> Option<usize> {
    attribute(attributes, name)?.trim().parse::<u32>().ok().map(|value| value as usize)
}

// 문단·표로 된 XML(docx·pptx·hwpx)과 표로 내보낸 HTML·엑셀 2003 XML에서 글과 표를 뽑는다.
fn markup(xml: &str, html: bool, out: &mut Writer) {
    // 읽는 중인 표. 표 안의 표는 바깥 칸의 글로 합친다.
    #[derive(Default)]
    struct Open {
        table: Table,
        row: usize,
        column: usize,
        span: usize,
        address: Option<(usize, usize)>,
        text: String,
    }
    let mut open: Vec<Open> = vec![];
    let mut keep = html;
    // 문단 속성(탭 위치), 옛 버전용 사본, 엑셀·HTML의 꾸밈 정보는 건너뛴다.
    let mut skip: Option<String> = None;
    tags(xml, |name, attributes, opens, single, before| {
        // 엑셀 2003 XML의 줄(Row)과 칸(Cell)은 HTML 표처럼 읽는다.
        let lower = match name.to_ascii_lowercase() {
            row if html && row == "row" => "tr".to_owned(),
            cell if html && cell == "cell" => "td".to_owned(),
            other => other,
        };
        if let Some(skipped) = &skip {
            if !opens && lower == *skipped {
                skip = None;
            }
            return true;
        }
        if keep && !before.is_empty() {
            let mut text = String::new();
            entities(before, &mut text);
            if html {
                text = text.split_whitespace().collect::<Vec<_>>().join(" ");
            }
            match open.last_mut() {
                Some(cell) => cell.text.push_str(&text),
                None => out.text(&text),
            }
        }
        let mut put = |open: &mut Vec<Open>, text: &str| match open.last_mut() {
            Some(cell) => cell.text.push_str(text),
            None => out.text(text),
        };
        match lower.as_str() {
            "documentproperties" | "officedocumentsettings" | "excelworkbook" | "worksheetoptions" | "bindata" if html && opens && !single => skip = Some(lower),
            "ppr" | "fallback" | "style" | "script" | "head" | "title" if opens && !single && (html || !matches!(lower.as_str(), "style" | "script" | "head" | "title")) => skip = Some(lower),
            "t" if !html => keep = opens && !single,
            "tab" if opens => put(&mut open, "\t"),
            "br" | "cr" | "linebreak" if opens => put(&mut open, "\n"),
            "p" | "div" | "li" if !opens || single => put(&mut open, "\n"),
            "tbl" | "table" => {
                if opens && !single {
                    if open.len() < MAX_TABLES {
                        open.push(Open::default());
                    }
                } else if let Some(done) = open.pop() {
                    match open.last_mut() {
                        Some(outer) => {
                            for text in done.table.cells.into_values().filter(|text| !text.trim().is_empty()) {
                                outer.text.push_str(text.trim());
                                outer.text.push('\n');
                            }
                        }
                        None => out.table(done.table),
                    }
                }
            }
            "worksheet" if html && opens => {
                let mut name = String::new();
                entities(attribute(attributes, "Name").unwrap_or("시트"), &mut name);
                out.title(&name);
            }
            // 엑셀 2003 XML은 빈 줄과 빈 칸을 빼고, 다음 줄·칸의 번호(Index)를 적는다.
            "tr" => {
                if let Some(table) = open.last_mut() {
                    if let (true, Some(index)) = (opens, number(attributes, "Index")) {
                        table.row = index.saturating_sub(1);
                    }
                    if !opens || single {
                        table.row += 1;
                    }
                    table.column = 0;
                }
            }
            "tc" | "td" | "th" => {
                if let Some(table) = open.last_mut() {
                    if opens {
                        table.text.clear();
                        table.address = None;
                        table.span = if html { number(attributes, "colspan").or_else(|| number(attributes, "MergeAcross").map(|more| more.saturating_add(1))).unwrap_or(1) } else { 1 };
                        if let Some(index) = number(attributes, "Index") {
                            table.column = index.saturating_sub(1);
                        }
                    }
                    if !opens || single {
                        let at = table.address.unwrap_or((table.row, table.column));
                        let text = std::mem::take(&mut table.text);
                        table.table.cells.insert(at, text);
                        table.column = at.1 + table.span.clamp(1, MAX_COLUMNS);
                    }
                }
            }
            // 워드의 가로로 합친 칸과 한글의 칸 위치
            "gridspan" => {
                if let (Some(table), Some(span)) = (open.last_mut(), number(attributes, "val")) {
                    table.span = span;
                }
            }
            "celladdr" => {
                if let (Some(table), Some(row), Some(column)) = (open.last_mut(), number(attributes, "rowAddr"), number(attributes, "colAddr")) {
                    table.address = Some((row, column));
                }
            }
            _ => {}
        }
        !out.full
    });
}

// 연 압축 문서와 앞으로 더 풀 수 있는 바이트
struct Archive {
    zip: zip::ZipArchive<std::fs::File>,
    left: u64,
}

// 압축 안의 파일 하나를 limit 바이트까지 읽는다.
fn part(archive: &mut Archive, name: &str, limit: u64) -> Option<Vec<u8>> {
    let file = archive.zip.by_name(name).ok()?;
    let limit = limit.min(archive.left);
    // 크기를 미리 잡아야 늘릴 때마다 버린 메모리가 쌓이지 않는다.
    let mut data = Vec::with_capacity(file.size().min(limit) as usize);
    file.take(limit).read_to_end(&mut data).ok()?;
    archive.left -= data.len() as u64;
    Some(data)
}

// 압축 안의 XML 하나를 글자로 읽는다.
fn xml(archive: &mut Archive, name: &str) -> String {
    let data = part(archive, name, PART).unwrap_or_default();
    String::from_utf8(data).unwrap_or_else(|error| String::from_utf8_lossy(error.as_bytes()).into_owned())
}

// 관계 파일(_rels)에서 id → 대상 경로를 읽는다.
fn relations(archive: &mut Archive, name: &str, folder: &str) -> BTreeMap<String, String> {
    let mut found = BTreeMap::new();
    tags(&xml(archive, name), |tag, attributes, _, _, _| {
        if let (true, Some(id), Some(target)) = (tag == "Relationship", attribute(attributes, "Id"), attribute(attributes, "Target")) {
            let target = target.strip_prefix('/').map(str::to_owned).unwrap_or_else(|| format!("{folder}/{target}"));
            found.insert(id.to_owned(), target);
        }
        true
    });
    found
}

// 워드: 본문 다음에 머리말·꼬리말·각주를 붙인다. 문서 번호가 머리말에만 있는 양식이 많다.
fn word(archive: &mut Archive, out: &mut Writer) {
    markup(&xml(archive, "word/document.xml"), false, out);
    out.end_text();
    let mut names: Vec<String> = archive.zip.file_names().filter(|name| ["word/header", "word/footer", "word/footnotes"].iter().any(|start| name.starts_with(start)) && name.ends_with(".xml")).map(str::to_owned).collect();
    names.sort();
    // 여러 구역에 되풀이해 적힌 줄은 한 번만 적는다.
    let (mut lines, mut seen) = (vec![], HashSet::new());
    for name in names {
        let mut one = Writer::new(64 * 1024, PREVIEW_ROWS);
        markup(&xml(archive, &name), false, &mut one);
        for text in plain(&one.finish().blocks).lines().map(str::trim).filter(|line| !line.is_empty()) {
            if seen.insert(text.to_owned()) {
                lines.push(text.to_owned());
            }
        }
    }
    if !lines.is_empty() {
        out.title("머리말·꼬리말·각주");
        out.text(&lines.join("\n"));
    }
}

// 순서를 적은 부분이 빠졌거나 깨진 문서에서 쓸 파일 번호 순서(slide1, slide2, …)
fn numbered(archive: &Archive, start: &str) -> Vec<String> {
    let mut names: Vec<String> = archive.zip.file_names().filter(|name| name.starts_with(start) && name.ends_with(".xml")).map(str::to_owned).collect();
    names.sort_by_key(|name| name[start.len()..name.len() - 4].parse::<u32>().unwrap_or(u32::MAX));
    names
}

// 파워포인트: 발표 순서대로 슬라이드를 읽는다.
fn slides(archive: &mut Archive, out: &mut Writer) {
    let targets = relations(archive, "ppt/_rels/presentation.xml.rels", "ppt");
    let mut names = vec![];
    tags(&xml(archive, "ppt/presentation.xml"), |tag, attributes, _, _, _| {
        // sldId에는 id와 r:id가 함께 있다. 관계 목록에 있는 쪽이 슬라이드다.
        if tag == "sldId" {
            names.extend(attributes.split(['"', '\'']).find_map(|value| targets.get(value)).cloned());
        }
        true
    });
    if names.is_empty() {
        names = numbered(archive, "ppt/slides/slide");
    }
    for (index, name) in names.iter().enumerate() {
        if out.full {
            break;
        }
        out.title(&format!("슬라이드 {}", index + 1));
        markup(&xml(archive, name), false, out);
    }
}

// 숫자 칸을 보여 주는 방식
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Format {
    General,
    Date,
    Time,
    DateTime,
    // 24시간을 넘겨 세는 누적 시간([h]:mm)
    Elapsed,
    Percent(usize),
    // 세 자리 쉼표 여부, 소수 자릿수, 줄여 보이는 천 단위 수(#,##0, 는 천 단위로 줄여 보인다)
    Number(bool, usize, i32),
}

// 엑셀 표시 형식 번호와 사용자 지정 형식 글자를 보여 줄 방식으로 바꾼다.
pub fn number_format(id: usize, code: Option<&str>) -> Format {
    match (id, code) {
        (_, Some(code)) => custom_format(code),
        (1, _) => Format::Number(false, 0, 0),
        (2, _) => Format::Number(false, 2, 0),
        (3 | 5 | 6 | 37 | 38 | 41 | 42, _) => Format::Number(true, 0, 0),
        (4 | 7 | 8 | 39 | 40 | 43 | 44, _) => Format::Number(true, 2, 0),
        (9, _) => Format::Percent(0),
        (10, _) => Format::Percent(2),
        (14..=17 | 27..=31 | 36 | 50..=54 | 57 | 58, _) => Format::Date,
        (46, _) => Format::Elapsed,
        (18..=21 | 32..=35 | 45 | 47 | 55 | 56, _) => Format::Time,
        (22, _) => Format::DateTime,
        _ => Format::General,
    }
}

// 사용자 지정 형식(예: yyyy"년" mm"월", #,##0.0, 0.0%)의 첫 구역만 본다.
fn custom_format(code: &str) -> Format {
    let mut plain = String::new();
    let mut chars = code.chars();
    while let Some(c) = chars.next() {
        match c {
            ';' => break,
            // 따옴표 안의 글자, [빨강] 같은 조건, 다음 한 글자를 그대로 쓰는 표시는 형식이 아니다.
            '"' => {
                chars.by_ref().find(|c| *c == '"');
            }
            '[' => {
                let inside: String = chars.by_ref().take_while(|c| *c != ']').collect();
                if matches!(inside.to_ascii_lowercase().as_str(), "h" | "hh" | "m" | "mm" | "s" | "ss") {
                    return Format::Elapsed;
                }
            }
            '\\' | '_' | '*' => {
                chars.next();
            }
            _ => plain.push(c.to_ascii_lowercase()),
        }
    }
    let plain = plain.replace("general", "");
    let date = plain.contains('y') || plain.contains('d') || plain.contains('m') && !plain.contains('h') && !plain.contains('s');
    let time = plain.contains('h') || plain.contains('s');
    let digit = |c: char| matches!(c, '0' | '#' | '?');
    let decimals = plain.split_once('.').map_or(0, |(_, tail)| tail.chars().take_while(|c| digit(*c)).count());
    // 마지막 숫자 자리 뒤의 쉼표는 천 단위로 줄여 보이라는 뜻이다.
    let (body, tail) = plain.rfind(digit).map_or(("", ""), |at| plain.split_at(at + 1));
    let thousands = tail.chars().take_while(|c| *c == ',').count() as i32;
    match (date, time) {
        (true, true) => Format::DateTime,
        (true, false) => Format::Date,
        (false, true) => Format::Time,
        _ if plain.contains('%') => Format::Percent(decimals),
        _ if body.contains([',', '0']) => Format::Number(body.contains(','), decimals, thousands),
        _ => Format::General,
    }
}

// 숫자를 표시 형식에 맞춰 글자로 바꾼다. 날짜는 1900년(또는 1904년)부터 센 날수다.
pub fn show_number(value: f64, format: Format, from_1904: bool) -> String {
    let moment = || {
        let base = if from_1904 { chrono::NaiveDate::from_ymd_opt(1904, 1, 1) } else { chrono::NaiveDate::from_ymd_opt(1899, 12, 30) }?;
        if !(0.0..2_958_466.0).contains(&value) {
            return None;
        }
        base.and_hms_opt(0, 0, 0)?.checked_add_signed(chrono::Duration::seconds((value * 86400.0).round() as i64))
    };
    let shown = match format {
        Format::Date => moment().map(|at| at.format("%Y-%m-%d").to_string()),
        Format::Time => moment().map(|at| at.format("%H:%M").to_string()),
        Format::DateTime => moment().map(|at| at.format("%Y-%m-%d %H:%M").to_string()),
        Format::Elapsed => moment().map(|_| (value * 1440.0).round() as i64).map(|minutes| format!("{}:{:02}", minutes / 60, minutes % 60)),
        Format::Percent(decimals) => Some(rounded(value * 100.0, decimals) + "%"),
        Format::Number(grouped, decimals, thousands) => {
            let text = rounded(value / 1000f64.powi(thousands), decimals);
            Some(if grouped { comma(&text) } else { text })
        }
        Format::General => None,
    };
    shown.unwrap_or_else(|| {
        let text = format!("{value:.10}");
        text.trim_end_matches('0').trim_end_matches('.').to_owned()
    })
}

// 엑셀처럼 5는 0에서 먼 쪽으로 올린다. 1.005처럼 이진수로 조금 작게 저장된 값도 15자리 기준으로 본다.
fn rounded(value: f64, decimals: usize) -> String {
    let decimals = decimals.min(10);
    let unit = 10f64.powi(decimals as i32);
    let scaled = value * unit;
    let value = if scaled.abs() < 1e14 { (scaled * (1.0 + 1e-15)).round() / unit } else { value };
    format!("{value:.decimals$}")
}

// 정수 부분에 세 자리마다 쉼표를 넣는다.
fn comma(text: &str) -> String {
    let (sign, digits) = text.strip_prefix('-').map_or(("", text), |rest| ("-", rest));
    let (whole, rest) = digits.split_once('.').map_or((digits, String::new()), |(whole, rest)| (whole, format!(".{rest}")));
    let grouped: Vec<&str> = whole.as_bytes().rchunks(3).rev().map(|part| std::str::from_utf8(part).unwrap_or("")).collect();
    format!("{sign}{}{rest}", grouped.join(","))
}

// 엑셀의 공유 글자 목록을 읽는다. 칸에는 이 목록의 번호만 적혀 있다.
fn shared_strings(xml: &str) -> Vec<String> {
    let mut shared: Vec<String> = vec![];
    let (mut inside, mut keep) = (false, false);
    tags(xml, |tag, _, opens, single, before| {
        if keep && inside {
            if let Some(last) = shared.last_mut() {
                entities(before, last);
            }
        }
        match tag {
            "si" => {
                inside = opens && !single;
                if opens {
                    shared.push(String::new());
                }
            }
            // 한자·일본어 덧말(rPh)은 글이 아니다.
            "rPh" => inside = !opens,
            "t" => keep = opens && !single,
            _ => {}
        }
        true
    });
    shared
}

// 칸 서식 번호마다 숫자를 보여 줄 방식을 읽는다.
fn cell_formats(xml: &str) -> Vec<Format> {
    let (mut codes, mut formats, mut inside) = (BTreeMap::new(), vec![], false);
    tags(xml, |tag, attributes, opens, _, _| {
        match tag {
            "numFmt" => {
                if let (Some(id), Some(code)) = (number(attributes, "numFmtId"), attribute(attributes, "formatCode")) {
                    let mut text = String::new();
                    entities(code, &mut text);
                    // 엑셀의 표시 형식은 255자까지다.
                    codes.insert(id, text.chars().take(255).collect());
                }
            }
            "cellXfs" => inside = opens,
            "xf" if inside && opens => {
                let id = number(attributes, "numFmtId").unwrap_or(0);
                formats.push(number_format(id, codes.get(&id).map(String::as_str)));
            }
            _ => {}
        }
        true
    });
    formats
}

// 엑셀: 시트마다 칸 값을 공유 글자·표시 형식과 합쳐 표로 만든다.
fn sheets(archive: &mut Archive, out: &mut Writer) {
    let shared = shared_strings(&xml(archive, "xl/sharedStrings.xml"));
    let formats = cell_formats(&xml(archive, "xl/styles.xml"));
    let targets = relations(archive, "xl/_rels/workbook.xml.rels", "xl");
    let (mut list, mut from_1904) = (vec![], false);
    tags(&xml(archive, "xl/workbook.xml"), |tag, attributes, _, _, _| {
        match tag {
            "workbookPr" => from_1904 = matches!(attribute(attributes, "date1904"), Some("1" | "true")),
            "sheet" => {
                let mut name = String::new();
                entities(attribute(attributes, "name").unwrap_or("시트"), &mut name);
                if matches!(attribute(attributes, "state"), Some("hidden" | "veryHidden")) {
                    name.push_str(" (숨긴 시트)");
                }
                if let Some(target) = attribute(attributes, "id").and_then(|id| targets.get(id)) {
                    list.push((name, target.clone()));
                }
            }
            _ => {}
        }
        true
    });
    if list.is_empty() {
        list = numbered(archive, "xl/worksheets/sheet").into_iter().enumerate().map(|(index, target)| (format!("시트 {}", index + 1), target)).collect();
    }
    let mut cut = false;
    for (name, target) in list {
        let (table, stopped) = sheet(&xml(archive, &target), &shared, &formats, from_1904, out);
        if !table.cells.is_empty() {
            out.title(&name);
            out.table(table);
            // 긴 시트는 앞부분만 보여 주고, 다음 시트는 이어서 읽는다.
            out.full = out.left == 0;
            cut |= stopped;
        }
        if out.full {
            break;
        }
    }
    out.full |= cut;
}

// 시트 하나를 표로 읽는다. 줄 제한에 걸려 중간에 멈췄는지도 돌려준다.
fn sheet(xml: &str, shared: &[String], formats: &[Format], from_1904: bool, out: &Writer) -> (Table, bool) {
    let mut table = Table::default();
    let (mut at, mut row, mut column, mut style) = ((0, 0), 0, 0, 0);
    let (mut kind, mut value, mut keep) = (String::new(), String::new(), false);
    let (mut size, mut filled, mut lines) = (0, 0, 0);
    tags(xml, |tag, attributes, opens, single, before| {
        if keep {
            entities(before, &mut value);
        }
        match tag {
            "row" if opens => {
                row = number(attributes, "r").map_or(row, |n| n.saturating_sub(1));
                column = 0;
                filled = table.cells.len();
            }
            "row" => {
                row += 1;
                lines += (table.cells.len() > filled) as usize;
                return lines <= out.rows;
            }
            "c" if opens => {
                at = attribute(attributes, "r").and_then(cell_address).unwrap_or((row, column));
                column = at.1 + 1;
                kind = attribute(attributes, "t").unwrap_or("").to_owned();
                style = number(attributes, "s").unwrap_or(0);
                value.clear();
            }
            "c" => {
                let shown = match kind.as_str() {
                    "s" => value.trim().parse::<usize>().ok().and_then(|index| shared.get(index)).cloned().unwrap_or_default(),
                    "b" => if value.trim() == "1" { "TRUE" } else { "FALSE" }.to_owned(),
                    "" | "n" => value.trim().parse().map(|n| show_number(n, formats.get(style).copied().unwrap_or(Format::General), from_1904)).unwrap_or_default(),
                    _ => value.clone(),
                };
                // 공백만 든 칸은 빈칸이다. 줄 수에도 넣지 않아 그 뒤의 글까지 읽는다.
                if !shown.trim().is_empty() {
                    size += shown.len();
                    table.cells.insert(at, shown);
                }
                return size < out.left;
            }
            "v" | "t" => keep = opens && !single,
            _ => {}
        }
        true
    });
    (table, lines > out.rows)
}

// "BC12" 같은 칸 이름을 (줄, 칸) 번호로 바꾼다.
fn cell_address(name: &str) -> Option<(usize, usize)> {
    let split = name.find(|c: char| c.is_ascii_digit())?;
    let column = name[..split].bytes().try_fold(0usize, |sum, c| c.is_ascii_uppercase().then(|| sum * 26 + (c - b'A') as usize + 1).filter(|n| *n < 100_000))?;
    Some((name[split..].parse::<usize>().ok()?.checked_sub(1)?, column.checked_sub(1)?))
}

// 압축 문서(docx·xlsx·pptx·hwpx)를 읽는다.
fn zipped(path: &Path, out: &mut Writer, image: &mut Option<Vec<u8>>) -> Result<(), &'static str> {
    let zip = std::fs::File::open(path).ok().and_then(|file| zip::ZipArchive::new(file).ok()).ok_or(DAMAGED)?;
    let mut archive = Archive { zip, left: UNPACKED };
    let inside = |archive: &Archive, start: &str| archive.zip.file_names().any(|name| name.starts_with(start));
    if inside(&archive, "word/") {
        word(&mut archive, out);
    } else if inside(&archive, "xl/") {
        sheets(&mut archive, out);
    } else if inside(&archive, "ppt/") {
        slides(&mut archive, out);
    } else if inside(&archive, "Contents/section") {
        // 암호를 건 hwpx는 구역이 암호화되어 있고 목록에 그 방법이 적힌다.
        if xml(&mut archive, "META-INF/manifest.xml").contains("encryption-data") {
            return Err(PASSWORD);
        }
        for name in numbered(&archive, "Contents/section") {
            markup(&xml(&mut archive, &name), false, out);
        }
    } else {
        return Err(DAMAGED);
    }
    *image = ["Preview/PrvImage.png", "docProps/thumbnail.jpeg", "docProps/thumbnail.png"].iter().find_map(|name| part(&mut archive, name, 8 * 1024 * 1024));
    Ok(())
}

// 구형 오피스·한글 문서(복합 파일)를 읽는다.
fn compound(path: &Path, out: &mut Writer, image: &mut Option<Vec<u8>>) -> Result<Option<String>, &'static str> {
    let ole = Ole::open(path).ok_or(DAMAGED)?;
    if ole.has("EncryptedPackage") {
        return Err(PASSWORD);
    }
    if ole.has("FileHeader") {
        *image = ole.stream("PrvImage", 8 * 1024 * 1024).filter(|data| !data.is_empty());
        return crate::hwp::read(&ole, out).ok_or(PASSWORD);
    }
    let read = if ole.has("WordDocument") {
        crate::legacy_office::word(&ole, out)
    } else if ole.has("Workbook") || ole.has("Book") {
        crate::legacy_office::excel(&ole, out)
    } else if ole.has("PowerPoint Document") {
        crate::legacy_office::slides(&ole, out)
    } else {
        return Err(DAMAGED);
    };
    read.map(|_| None).ok_or(PASSWORD)
}

// 쉼표·탭으로 나눈 글을 표로 만든다. 따옴표 안의 쉼표와 줄바꿈은 값이다.
fn separated(text: &str, separator: char, out: &mut Writer) {
    let mut table = Table::default();
    let (mut row, mut column, mut value, mut quoted) = (0, 0, String::new(), false);
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' if quoted && chars.peek() == Some(&'"') => {
                value.push('"');
                chars.next();
            }
            '"' if quoted || value.is_empty() => quoted = !quoted,
            '\n' if !quoted => {
                table.cells.insert((row, column), std::mem::take(&mut value));
                (row, column) = (row + 1, 0);
                if row > out.rows {
                    break;
                }
            }
            _ if c == separator && !quoted => {
                table.cells.insert((row, column), std::mem::take(&mut value));
                column += 1;
            }
            '\r' => {}
            _ => value.push(c),
        }
    }
    table.cells.insert((row, column), value);
    out.table(table);
}

// 이 앱이 글을 읽는 오피스·한글 확장자인지 확인한다.
pub fn office(extension: &str) -> bool {
    ["hwp", "hwt", "hwpx", "doc", "dot", "docx", "docm", "dotx", "xls", "xlt", "xlsx", "xlsm", "xltx", "ppt", "pps", "pptx", "pptm", "ppsx"].contains(&extension)
}

// 문서를 읽는다. 글자는 limit 바이트, 표는 rows 줄까지만 모으고, 읽지 못하면 이유를 남긴다.
pub fn read(path: &Path, extension: &str, limit: usize, rows: usize) -> std::io::Result<Document> {
    let mut head = vec![];
    std::fs::File::open(path)?.take(limit as u64 * 2).read_to_end(&mut head)?;
    let mut out = Writer::new(limit, rows);
    let (mut image, mut notice) = (None, None);
    if office(extension) {
        let result = if head.starts_with(b"PK\x03\x04") {
            zipped(path, &mut out, &mut image).map(|_| None)
        } else if head.starts_with(&SIGNATURE) {
            compound(path, &mut out, &mut image)
        } else if head.is_empty() {
            Ok(None)
        } else if head.starts_with(b"%PDF-") {
            Err("확장자와 실제 형식이 다른 파일입니다. 기본 앱으로 열어 확인해 주세요.")
        } else if head.starts_with(b"{\\rtf") {
            out.text(&crate::legacy_office::rich_text(&head));
            Ok(None)
        } else if readable(&head) {
            // 사내 시스템이 내려 주는 .xls·.doc은 HTML 표나 탭으로 나눈 글인 경우가 많다.
            let text = crate::content::decode(&head);
            if text.trim_start().starts_with('<') {
                markup(&text, true, &mut out);
            } else if extension.starts_with("xl") {
                separated(&text, '\t', &mut out);
            } else {
                out.text(&text);
            }
            Ok(None)
        } else if head.starts_with(b"HWP Document File") {
            Err("한글 97 이전 형식이라 읽을 수 없습니다. 한글에서 새 형식으로 다시 저장하면 볼 수 있습니다.")
        } else {
            Err(SECURED)
        };
        match result {
            Ok(value) => notice = value,
            Err(reason) => notice = Some(reason.to_owned()),
        }
    } else if extension == "pdf" {
        // PDF 화면은 따로 그리므로 여기서는 읽을 수 있는 파일인지만 확인한다.
        if !head.windows(5).take(1024).any(|part| part == b"%PDF-") && !head.is_empty() {
            notice = Some(SECURED.to_owned());
        }
    } else if extension == "zip" {
        notice = listing(path, &mut out).err().map(str::to_owned);
    } else if !readable(&head) {
        notice = Some(if crate::content::TEXT_TYPES.contains(&extension) { SECURED } else { UNKNOWN }.to_owned());
    } else {
        let text = crate::content::decode(&head);
        match extension {
            "csv" => separated(&text, ',', &mut out),
            "tsv" => separated(&text, '\t', &mut out),
            "rtf" => out.text(&crate::legacy_office::rich_text(&head)),
            _ => {
                // 글자 파일은 빈 줄까지 그대로 보여 준다.
                let mut end = text.len().min(limit);
                while !text.is_char_boundary(end) {
                    end -= 1;
                }
                if end > 0 {
                    out.blocks.push(Block::Text { text: text[..end].to_owned() });
                }
                out.full = end < text.len() || head.len() as u64 >= limit as u64 * 2;
            }
        }
    }
    Ok(Document { image, notice, ..out.finish() })
}

// 글자 파일인지 본다. 이진 파일이나 보안 프로그램이 감싼 파일에는 제어 문자가 많이 섞여 있다.
fn readable(head: &[u8]) -> bool {
    let sample = &head[..head.len().min(4096)];
    // 줄바꿈·탭과 옛 프로그램이 쓰는 파일 끝(0x1a)·화면 색(0x1b) 표시는 글자 파일에도 나온다.
    let control = sample.iter().filter(|byte| **byte < 32 && !matches!(byte, 9..=13 | 0x1a | 0x1b)).count();
    head.starts_with(&[0xff, 0xfe]) || head.starts_with(&[0xfe, 0xff]) || control * 50 <= sample.len()
}

// 압축 안의 파일 이름. 윈도우·알집의 옛 방식은 완성형(CP949)으로 적으므로 UTF-8이 아니면 그렇게 읽는다.
pub fn zip_name<R: Read>(item: &zip::read::ZipFile<'_, R>) -> String {
    crate::content::decode(item.name_raw()).replace('\\', "/")
}

// 압축을 풀지 않고 안에 든 파일의 이름·크기·날짜를 표로 만든다.
fn listing(path: &Path, out: &mut Writer) -> Result<(), &'static str> {
    let mut archive = std::fs::File::open(path).ok().and_then(|file| zip::ZipArchive::new(file).ok()).ok_or(DAMAGED)?;
    let mut rows = vec![["이름".to_owned(), "크기".into(), "수정한 날짜".into()]];
    for index in 0..archive.len().min(out.rows) {
        let Ok(item) = archive.by_index_raw(index) else { continue };
        let size = if item.is_dir() { String::new() } else { comma(&item.size().div_ceil(1024).to_string()) + "KB" };
        let date = item.last_modified().map(|at| format!("{}-{:02}-{:02} {:02}:{:02}", at.year(), at.month(), at.day(), at.hour(), at.minute())).unwrap_or_default();
        rows.push([zip_name(&item), size, date]);
    }
    out.title(&format!("압축 파일 안의 항목 {}개", archive.len()));
    out.table(Table { cells: rows.into_iter().enumerate().flat_map(|(row, cells)| cells.into_iter().enumerate().map(move |(column, text)| ((row, column), text))).collect() });
    out.full |= archive.len() > out.rows;
    Ok(())
}

// 문서 조각을 글자만 이어 붙인다. 표의 칸은 탭, 줄은 줄바꿈으로 나눈다.
pub fn plain(blocks: &[Block]) -> String {
    let mut out = String::new();
    for block in blocks {
        match block {
            Block::Title { text } | Block::Text { text } => out.push_str(text),
            Block::Table { rows } => out.push_str(&rows.iter().map(|row| row.join("\t")).collect::<Vec<_>>().join("\n")),
        }
        out.push('\n');
    }
    out
}

// 그림 형식을 앞부분 바이트로 알아낸다.
fn image_type(data: &[u8]) -> Option<&'static str> {
    [(&b"\x89PNG"[..], "png"), (b"\xff\xd8\xff", "jpeg"), (b"GIF8", "gif"), (b"BM", "bmp")].iter().find(|(magic, _)| data.starts_with(magic)).map(|(_, name)| *name)
}

// 오피스가 문서를 여는 동안 같은 폴더에 남기는 숨은 파일의 이름. 여는 사람의 이름이 들어 있다.
// 엑셀·파워포인트는 문서 이름 앞에 ~$를 붙이고, 워드는 이름이 8글자 이상이면 앞 두 글자, 7글자면 한 글자를 ~$로 바꾼다.
fn owner_file(name: &str) -> String {
    let (stem, extension) = name.rsplit_once('.').unwrap_or((name, ""));
    let word = ["doc", "docx", "docm", "dot", "dotx", "rtf"].contains(&extension.to_lowercase().as_str());
    let cut = if word { stem.encode_utf16().count().saturating_sub(6).min(2) } else { 0 };
    format!("~${}", name.chars().skip(cut).collect::<String>())
}

// ~$ 파일에 적힌 이름. 앞에 옛 글자표로, 54(워드)나 55(엑셀)째 바이트부터 유니코드로 한 번 더 있다.
fn owner_name(data: &[u8]) -> Option<String> {
    let wide = [54, 55].iter().find_map(|at| {
        let length = u16_at(data, *at) as usize;
        let text = utf16(data.get(at + 2..at + 2 + length * 2)?);
        (1..=54).contains(&length).then_some(text).filter(|text| !text.chars().any(|c| c.is_control() || c == '\u{fffd}'))
    });
    let short = || data.get(1..1 + *data.first()? as usize).map(crate::content::decode);
    wide.or_else(short).map(|text| text.trim().to_owned()).filter(|text| !text.is_empty())
}

// 이 PC에서 파일을 열어 둔 프로그램의 이름(예: 한글 2022)
#[cfg(windows)]
fn holder(path: &Path) -> Option<String> {
    use std::ptr::null;
    use windows_sys::Win32::System::RestartManager::{RmEndSession, RmGetList, RmRegisterResources, RmStartSession, CCH_RM_SESSION_KEY, RM_PROCESS_INFO};
    let file: Vec<u16> = crate::file_clipboard::path_text(path).encode_utf16().chain([0]).collect();
    let mut key = [0u16; CCH_RM_SESSION_KEY as usize + 1];
    let (mut session, mut needed, mut count, mut reason) = (0, 0, 16, 0);
    // SAFETY: 끝에 0을 붙인 경로와 크기를 함께 넘긴 목록만 쓰고, 시작한 세션은 반드시 닫는다.
    unsafe {
        if RmStartSession(&mut session, 0, key.as_mut_ptr()) != 0 {
            return None;
        }
        let mut list: [RM_PROCESS_INFO; 16] = std::mem::zeroed();
        let found = RmRegisterResources(session, 1, &file.as_ptr(), 0, null(), 0, null()) == 0 && RmGetList(session, &mut needed, &mut count, list.as_mut_ptr(), &mut reason) == 0 && count > 0;
        RmEndSession(session);
        let name = &list[0].strAppName;
        found.then(|| String::from_utf16_lossy(&name[..name.iter().position(|letter| *letter == 0).unwrap_or(name.len())])).filter(|name| !name.trim().is_empty())
    }
}

// 이 문서를 지금 누가 편집하는지 찾는다. 오피스는 숨은 ~$ 파일에, LibreOffice는 .~lock 파일에 이름을 남긴다.
pub fn editor(path: &Path) -> Option<String> {
    use unicode_normalization::UnicodeNormalization;
    let name: String = path.file_name()?.to_str()?.nfc().collect();
    let folder = path.parent()?;
    // 윈도우에서는 편집 중인 문서에 쓸 수 없다. 쓸 수 있으면 ~$ 파일은 비정상 종료로 남은 것이다. 파일은 바꾸지 않는다.
    #[cfg(windows)]
    let locked = match std::fs::OpenOptions::new().write(true).open(path) {
        Ok(_) => return None,
        Err(error) => error.raw_os_error() == Some(32),
    };
    // 맥에서는 잠겼는지 알 수 없어, 일주일 넘은 ~$ 파일은 비정상 종료로 남은 것으로 본다.
    #[cfg(not(windows))]
    let locked = false;
    let owner = owner_file(&name);
    let recent = |file: &Path| std::fs::metadata(file).and_then(|data| data.modified()).is_ok_and(|time| time.elapsed().is_ok_and(|age| age.as_secs() < 7 * 24 * 3600) || time.elapsed().is_err());
    let file = folder.join(&owner);
    if let Some(data) = std::fs::read(&file).ok().filter(|data| data.len() <= 1024 && (locked || recent(&file))) {
        let user = owner_name(&data).unwrap_or_else(|| "다른 사용자".into());
        // 워드는 앞 두 글자만 다른 문서끼리 ~$ 파일의 이름이 같다. 어느 문서인지 알 수 없으면 그렇다고 알린다.
        let same = |other: &str| other != name && !other.starts_with("~$") && owner_file(other) == owner;
        let unsure = !locked && std::fs::read_dir(folder).is_ok_and(|items| items.flatten().any(|item| item.file_name().to_str().is_some_and(|other| same(&other.nfc().collect::<String>()))));
        return Some(if unsure { format!("{user}(이름이 비슷한 다른 문서일 수 있음)") } else { user });
    }
    if let Ok(lock) = std::fs::read_to_string(folder.join(format!(".~lock.{name}#"))) {
        let user = lock.split(',').map(str::trim).find(|part| !part.is_empty()).unwrap_or("다른 사용자");
        return Some(user.to_owned());
    }
    // 이름을 남기지 않는 프로그램(한글 등)도 쓰기를 막아 두므로 쓰는 중인 것은 알 수 있다.
    #[cfg(windows)]
    if locked {
        return Some(holder(path).map_or_else(|| "다른 PC의 사용자".into(), |app| format!("이 PC의 {app}")));
    }
    None
}

// 미리보기 창에 보낼 문서 내용: 조각들, 첫 장 그림, 읽지 못한 이유, 편집 중인 사람
pub fn preview(engine: &Engine, location: &Location) -> Result<Value, String> {
    let path = engine.resolve(location)?;
    let extension = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    let document = guarded(|| read(&path, &extension, PREVIEW_TEXT, PREVIEW_ROWS))?.map_err(|error| crate::operations::explain(error, &path, &path))?;
    let image = document.image.as_deref().and_then(|data| Some(format!("data:image/{};base64,{}", image_type(data)?, STANDARD.encode(data))));
    Ok(json!({
        "blocks": document.blocks,
        "image": image,
        "notice": document.notice,
        "truncated": document.truncated,
        "editor": editor(&path),
    }))
}
