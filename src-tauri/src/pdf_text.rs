// PDF에서 본문 글자를 뽑는다(본문 검색용). 페이지 내용의 글자 연산자를 읽고, 글꼴 표로 글자 코드를 유니코드로 바꾼다.
// 글자가 놓인 자리를 따라가 이어진 글자는 붙이고, 떨어진 글은 띄우고, 다른 줄은 나눈다. 그림·OCR·암호는 다루지 않는다.
use flate2::read::ZlibDecoder;
use std::{
    collections::{HashMap, HashSet},
    io::Read,
    ops::Range,
    rc::Rc,
};

// 압축을 푼 내용의 최대 크기
const MAX_STREAM: usize = 32 * 1024 * 1024;
// 겹친 목록·사전과 겹친 양식(XObject)의 최대 깊이
const MAX_DEPTH: usize = 24;
const MAX_FORMS: usize = 8;
// 목록 하나의 최대 길이, 글꼴 표 하나에서 펼칠 글자 수, 문서 하나에서 읽을 값의 수. 일부러 망가뜨린 파일에서 멈추지 않게 한다.
const MAX_ITEMS: usize = 200_000;
const MAX_CODES: usize = 200_000;
const MAX_STEPS: usize = 20_000_000;

// PDF 값 하나. 이름과 낱말은 원본 바이트를 그대로 가리킨다.
#[derive(Clone)]
enum Value<'a> {
    Number(f64),
    Name(&'a [u8]),
    Text(Vec<u8>),
    List(Vec<Value<'a>>),
    Dict(Vec<(&'a [u8], Value<'a>)>),
    // 다른 객체를 가리키는 "번호 세대 R"
    Reference(u32),
    // 연산자·true·null 같은 낱말
    Word(&'a [u8]),
}

impl<'a> Value<'a> {
    fn number(&self) -> Option<f64> {
        if let Value::Number(number) = self { Some(*number) } else { None }
    }

    // 이름 값인지 확인한다.
    fn is(&self, name: &str) -> bool {
        matches!(self, Value::Name(own) if *own == name.as_bytes())
    }

    // 사전에 적힌 값. 참조는 따라가지 않는다.
    fn entry(&self, key: &str) -> Option<&Value<'a>> {
        let Value::Dict(items) = self else { return None };
        items.iter().find(|(name, _)| *name == key.as_bytes()).map(|(_, value)| value)
    }
}

// from부터 needle이 처음 나오는 자리
fn find(data: &[u8], needle: &[u8], from: usize) -> Option<usize> {
    let mut at = from;
    loop {
        at += data.get(at..)?.iter().position(|byte| *byte == needle[0])?;
        if data[at..].starts_with(needle) {
            return Some(at);
        }
        at += 1;
    }
}

// 공백 문자인지 확인한다(PDF는 0도 공백으로 본다).
fn space(byte: u8) -> bool {
    byte == 0 || byte.is_ascii_whitespace()
}

// 바이트에서 값을 차례로 읽는다.
struct Reader<'a> {
    data: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn new(data: &'a [u8], at: usize) -> Self {
        Reader { data, at }
    }

    fn rest(&self) -> &'a [u8] {
        self.data.get(self.at..).unwrap_or(&[])
    }

    // 조건에 맞는 동안 읽은 바이트
    fn take(&mut self, keep: impl Fn(u8) -> bool) -> &'a [u8] {
        let rest = self.rest();
        let taken = &rest[..rest.iter().position(|byte| !keep(*byte)).unwrap_or(rest.len())];
        self.at += taken.len();
        taken
    }

    // 공백과 주석(%부터 줄 끝)을 건너뛴다.
    fn skip(&mut self) {
        loop {
            self.take(space);
            if self.rest().first() != Some(&b'%') {
                return;
            }
            self.take(|byte| byte != b'\n' && byte != b'\r');
        }
    }

    // 다음 값 하나. 끝이면 None이고, 부를 때마다 적어도 한 글자는 나아간다.
    fn next(&mut self, depth: usize) -> Option<Value<'a>> {
        self.skip();
        let rest = self.rest();
        let first = *rest.first()?;
        if rest.starts_with(b"<<") {
            self.at += 2;
            let mut items = self.items(b">>", depth).into_iter();
            let mut pairs = vec![];
            while let (Some(key), Some(value)) = (items.next(), items.next()) {
                if let Value::Name(name) = key {
                    pairs.push((name, value));
                }
            }
            return Some(Value::Dict(pairs));
        }
        self.at += 1;
        let regular = |byte: u8| !space(byte) && !b"()<>[]{}/%".contains(&byte);
        Some(match first {
            b'[' => Value::List(self.items(b"]", depth)),
            b'(' => Value::Text(self.string()),
            b'<' => {
                let digits = hex(self.take(|byte| byte != b'>'));
                self.at += 1;
                Value::Text(digits)
            }
            b'/' => Value::Name(self.take(regular)),
            _ => {
                let start = self.at - 1;
                if regular(first) {
                    self.take(regular);
                }
                let word = &self.data[start..self.at];
                if first.is_ascii_digit() || b"+-.".contains(&first) {
                    // "--5"처럼 잘못 적은 수는 0으로 본다.
                    Value::Number(std::str::from_utf8(word).ok().and_then(|word| word.parse::<f64>().ok()).unwrap_or(0.0))
                } else {
                    Value::Word(word)
                }
            }
        })
    }

    // 닫는 표시까지의 값들. "번호 세대 R"은 참조 하나로 묶는다.
    fn items(&mut self, close: &[u8], depth: usize) -> Vec<Value<'a>> {
        let mut items: Vec<Value> = vec![];
        while depth < MAX_DEPTH && items.len() < MAX_ITEMS {
            self.skip();
            if self.rest().starts_with(close) {
                self.at += close.len();
                break;
            }
            match self.next(depth + 1) {
                Some(Value::Word(b"R")) if items.len() >= 2 => {
                    items.pop();
                    let number = items.pop().and_then(|value| value.number()).unwrap_or(0.0);
                    items.push(Value::Reference(number as u32));
                }
                Some(value) => items.push(value),
                None => break,
            }
        }
        items
    }

    // 괄호 글자열의 내용. 짝이 맞는 괄호와 \로 적은 글자를 푼다.
    fn string(&mut self) -> Vec<u8> {
        let mut text = vec![];
        let mut depth = 1;
        while let Some(&byte) = self.rest().first() {
            self.at += 1;
            match byte {
                b'(' => depth += 1,
                b')' => {
                    depth -= 1;
                    if depth == 0 {
                        break;
                    }
                }
                b'\\' => {
                    let Some(&escaped) = self.rest().first() else { break };
                    self.at += 1;
                    match escaped {
                        b'n' => text.push(b'\n'),
                        b'r' => text.push(b'\r'),
                        b't' => text.push(b'\t'),
                        b'b' | b'f' | b'\n' => {}
                        // 줄 끝의 \는 다음 줄로 이어진다는 뜻이다.
                        b'\r' => self.at += usize::from(self.rest().first() == Some(&b'\n')),
                        b'0'..=b'7' => {
                            let mut code = u32::from(escaped - b'0');
                            for _ in 0..2 {
                                let Some(&digit @ b'0'..=b'7') = self.rest().first() else { break };
                                self.at += 1;
                                code = code * 8 + u32::from(digit - b'0');
                            }
                            text.push(code as u8);
                        }
                        other => text.push(other),
                    }
                    continue;
                }
                _ => {}
            }
            text.push(byte);
        }
        text
    }
}

// 16진수 글자를 바이트로 바꾼다. 홀수 개면 끝에 0이 있는 것으로 본다.
fn hex(text: &[u8]) -> Vec<u8> {
    let digits: Vec<u8> = text.iter().filter_map(|byte| (*byte as char).to_digit(16)).map(|digit| digit as u8).collect();
    digits.chunks(2).map(|pair| pair[0] << 4 | pair.get(1).unwrap_or(&0)).collect()
}

// ASCII85로 적은 내용을 바이트로 바꾼다.
fn ascii85(data: &[u8]) -> Vec<u8> {
    let mut out = vec![];
    let mut group: Vec<u32> = vec![];
    let number = |group: &[u32]| group.iter().fold(0u32, |sum, digit| sum.wrapping_mul(85).wrapping_add(*digit)).to_be_bytes();
    for &byte in data {
        match byte {
            b'~' => break,
            b'z' if group.is_empty() => out.extend([0; 4]),
            b'!'..=b'u' => group.push(u32::from(byte - b'!')),
            _ => {}
        }
        if group.len() == 5 {
            out.extend(number(&group));
            group.clear();
        }
    }
    if group.len() > 1 {
        let keep = group.len() - 1;
        group.resize(5, 84);
        out.extend(&number(&group)[..keep]);
    }
    out
}

// UTF-16BE 바이트를 글자로 바꾼다.
fn utf16(bytes: &[u8]) -> String {
    let units: Vec<u16> = bytes.chunks(2).map(|pair| u16::from_be_bytes([pair[0], *pair.get(1).unwrap_or(&0)])).collect();
    String::from_utf16_lossy(&units)
}

// 사전에 적힌 설명 글(ActualText)을 읽는다. 표시가 없으면 Latin-1로 본다.
fn description(bytes: &[u8]) -> String {
    match bytes {
        [0xfe, 0xff, rest @ ..] => utf16(rest),
        [0xef, 0xbb, 0xbf, rest @ ..] => String::from_utf8_lossy(rest).into_owned(),
        _ => bytes.iter().map(|byte| *byte as char).collect(),
    }
}

// 파일 안의 객체들. 값은 필요할 때 자리로 가서 읽는다.
struct Document<'a> {
    data: &'a [u8],
    // 객체 스트림(ObjStm)의 압축을 푼 내용
    packed: Vec<Vec<u8>>,
    // 객체 번호 → (0이면 파일, 아니면 packed의 순번, 그 안의 자리)
    places: HashMap<u32, (usize, usize)>,
}

impl<'a> Document<'a> {
    // "번호 세대 obj"를 모두 찾는다. 파일 끝의 목차가 망가졌어도 읽을 수 있다.
    fn open(data: &'a [u8]) -> Self {
        let mut document = Document { data, packed: vec![], places: HashMap::new() };
        let mut at = 0;
        while let Some(found) = find(data, b"obj", at) {
            at = found + 3;
            let head = &data[found.saturating_sub(24)..found];
            let mut words = head.rsplit(|byte| space(*byte)).filter(|word| !word.is_empty());
            let (Some(generation), Some(number)) = (words.next(), words.next()) else { continue };
            // 앞 객체의 끝과 붙어 있으면(endobj12 0 obj) 뒤쪽 숫자만 읽는다.
            let digits = &number[number.iter().rposition(|byte| !byte.is_ascii_digit()).map_or(0, |last| last + 1)..];
            let number = std::str::from_utf8(digits).ok().and_then(|digits| digits.parse().ok());
            if let (Some(number), true) = (number, generation.iter().all(u8::is_ascii_digit)) {
                document.places.insert(number, (0, at));
            }
        }
        document.unpack();
        document
    }

    // 객체 스트림에 묶여 있는 작은 객체의 자리를 더한다.
    fn unpack(&mut self) {
        let mut groups: Vec<u32> = self.places.keys().copied().filter(|number| self.object(*number).entry("Type").is_some_and(|kind| kind.is("ObjStm"))).collect();
        groups.sort_unstable();
        for group in groups {
            let first = self.get(&self.object(group), "First").and_then(|first| first.number()).unwrap_or(0.0) as usize;
            let Some(bytes) = self.stream(&Value::Reference(group)) else { continue };
            let mut header = Reader::new(&bytes[..first.min(bytes.len())], 0);
            let mut places = vec![];
            while let (Some(number), Some(offset)) = (header.next(0).and_then(|v| v.number()), header.next(0).and_then(|v| v.number())) {
                places.push((number as u32, first.saturating_add(offset as usize)));
            }
            self.packed.push(bytes);
            for (number, at) in places {
                self.places.entry(number).or_insert((self.packed.len(), at));
            }
        }
    }

    // 객체의 값. 없는 번호는 null과 같다.
    fn object(&self, number: u32) -> Value<'_> {
        let Some(&(source, at)) = self.places.get(&number) else { return Value::Word(b"null") };
        let data = if source == 0 { self.data } else { &self.packed[source - 1] };
        Reader::new(data, at).next(0).unwrap_or(Value::Word(b"null"))
    }

    // 참조면 가리키는 값으로 바꾼다.
    fn resolve<'b>(&'b self, value: &Value<'b>) -> Value<'b> {
        let mut value = value.clone();
        for _ in 0..8 {
            let Value::Reference(number) = value else { break };
            value = self.object(number);
        }
        value
    }

    // 사전에서 키의 값을 찾고, 참조면 따라간다.
    fn get<'b>(&'b self, dict: &Value<'b>, key: &str) -> Option<Value<'b>> {
        dict.entry(key).map(|value| self.resolve(value))
    }

    // 목록이면 그 값들을, 아니면 빈 목록을 돌려준다.
    fn list<'b>(&'b self, dict: &Value<'b>, key: &str) -> Vec<Value<'b>> {
        if let Some(Value::List(items)) = self.get(dict, key) { items } else { vec![] }
    }

    // 스트림이 파일에서 차지하는 범위. 적힌 길이가 맞지 않으면 endstream을 찾는다.
    fn range(&self, number: u32) -> Option<Range<usize>> {
        let &(0, at) = self.places.get(&number)? else { return None };
        let mut reader = Reader::new(self.data, at);
        let dict = reader.next(0)?;
        reader.skip();
        if !reader.rest().starts_with(b"stream") {
            return None;
        }
        let mut start = reader.at + 6;
        start += usize::from(self.data.get(start) == Some(&b'\r'));
        start += usize::from(self.data.get(start) == Some(&b'\n'));
        let start = start.min(self.data.len());
        if let Some(length) = self.get(&dict, "Length").and_then(|length| length.number()) {
            let mut end = Reader::new(self.data, start.saturating_add(length as usize));
            end.take(space);
            if end.rest().starts_with(b"endstream") {
                return Some(start..start + length as usize);
            }
        }
        Some(start..find(self.data, b"endstream", start).unwrap_or(self.data.len()))
    }

    // 스트림의 압축을 푼 내용. 그림에만 쓰는 압축이면 None이다.
    fn stream(&self, value: &Value) -> Option<Vec<u8>> {
        let Value::Reference(number) = value else { return None };
        let mut bytes = self.data[self.range(*number)?].to_vec();
        let dict = self.object(*number);
        let filters = match self.get(&dict, "Filter") {
            Some(Value::List(filters)) => filters,
            Some(filter @ Value::Name(_)) => vec![filter],
            _ => vec![],
        };
        for filter in filters {
            bytes = match self.resolve(&filter) {
                Value::Name(b"FlateDecode" | b"Fl") => {
                    let mut out = vec![];
                    // 끝부분이 손상돼도 읽은 데까지는 쓴다.
                    let _ = ZlibDecoder::new(&bytes[..]).take(MAX_STREAM as u64).read_to_end(&mut out);
                    out
                }
                Value::Name(b"ASCII85Decode" | b"A85") => ascii85(&bytes),
                Value::Name(b"ASCIIHexDecode" | b"AHx") => hex(&bytes),
                _ => return None,
            };
        }
        Some(bytes)
    }

    // 쪽과 그 쪽이 쓰는 자원을 문서 순서대로 모은다. 쪽 나무가 끊어졌으면 쪽 객체를 번호 순서로 읽는다.
    fn pages(&self) -> Vec<(Value<'_>, Option<Value<'_>>)> {
        let of_type = |kind: &str| {
            let mut numbers: Vec<u32> = self.places.keys().copied().filter(|number| self.object(*number).entry("Type").is_some_and(|value| value.is(kind))).collect();
            numbers.sort_unstable();
            numbers
        };
        let mut pages = vec![];
        let mut seen = HashSet::new();
        let mut waiting: Vec<(Value, Option<Value>)> = of_type("Catalog").iter().filter_map(|number| self.object(*number).entry("Pages").cloned()).map(|root| (root, None)).collect();
        while let Some((node, inherited)) = waiting.pop() {
            if matches!(node, Value::Reference(number) if !seen.insert(number)) {
                continue;
            }
            let node = self.resolve(&node);
            let resources = self.get(&node, "Resources").or(inherited);
            if node.entry("Kids").is_some() {
                waiting.extend(self.list(&node, "Kids").into_iter().rev().map(|kid| (kid, resources.clone())));
            } else {
                pages.push((node, resources));
            }
        }
        if pages.is_empty() {
            pages = of_type("Page").iter().map(|number| self.object(*number)).map(|page| (page.clone(), self.get(&page, "Resources"))).collect();
        }
        pages
    }

    // 쪽 내용. 여러 스트림으로 나뉘어 있으면 이어 붙인다.
    fn contents(&self, page: &Value) -> Vec<u8> {
        let Some(contents) = page.entry("Contents") else { return vec![] };
        let parts = if let Value::List(parts) = self.resolve(contents) { parts } else { vec![contents.clone()] };
        let mut bytes = vec![];
        for part in parts {
            bytes.extend(self.stream(&part).unwrap_or_default());
            bytes.push(b'\n');
            if bytes.len() > MAX_STREAM {
                break;
            }
        }
        bytes
    }
}

// 글자 코드를 유니코드로 바꾸는 방법
enum Encoding {
    // 글꼴에 든 대응표(ToUnicode)
    Table(HashMap<u32, String>),
    // 1바이트 영문
    Latin,
    // 코드가 곧 유니코드(UTF-16BE)
    Unicode,
    // 완성형 한글(1·2바이트 섞임)
    Korean,
    // 한글 글꼴의 글자 번호(Adobe-Korea1). 맥 기본 글꼴은 대응표 없이 이 번호만 적는다.
    KoreanNumbers,
    // 알 수 없음
    Unknown,
}

// 한글 글꼴의 글자 번호를 완성형 바이트로 바꾼다. 영문과 한글은 완성형 순서로 늘어서 있어 표가 필요 없다.
fn korean_bytes(number: u32) -> Vec<u8> {
    let (lead, trail) = match number {
        1..=95 => return vec![number as u8 + 0x1f],
        // 완성형 한글 2,350자
        1086..=3435 => (0xb0 + (number - 1086) / 94, 0xa1 + (number - 1086) % 94),
        // 확장 완성형 한글 8,822자: 앞 32줄은 178자, 뒤는 84자씩이다.
        9333..=18154 => {
            let order = number - 9333;
            let (lead, order) = if order < 32 * 178 { (0x81 + order / 178, order % 178) } else { (0xa1 + (order - 32 * 178) / 84, (order - 32 * 178) % 84) };
            (lead, match order {
                0..=25 => 0x41 + order,
                26..=51 => 0x61 + order - 26,
                _ => 0x81 + order - 52,
            })
        }
        _ => return vec![b' '],
    };
    vec![lead as u8, trail as u8]
}

// 글꼴 하나: 글자를 읽는 방법과 글자 폭(글자 크기 1 기준)
struct Font {
    encoding: Encoding,
    // 글자 코드가 2바이트인 글꼴인지, 대응표에 없는 글자를 영문으로 읽을지
    wide: bool,
    latin: bool,
    widths: HashMap<u32, f64>,
    width: f64,
}

// 글자열 하나를 읽은 결과: 글, 전체 폭, 글자 수, 빈칸 수
#[derive(Default)]
struct Shown {
    text: String,
    width: f64,
    count: usize,
    spaces: usize,
}

impl Font {
    // 글꼴 사전에서 유니코드 표와 글자 폭을 읽는다.
    fn load(document: &Document, dict: &Value) -> Font {
        let wide = document.get(dict, "Subtype").is_some_and(|kind| kind.is("Type0"));
        let name = if let Some(Value::Name(name)) = document.get(dict, "Encoding") { String::from_utf8_lossy(name).into_owned() } else { String::new() };
        let table = dict.entry("ToUnicode").and_then(|table| document.stream(table)).map(|bytes| unicode_table(&bytes)).unwrap_or_default();
        let child = document.list(dict, "DescendantFonts").first().map(|child| document.resolve(child));
        let korean = || matches!(child.as_ref().and_then(|child| document.get(child, "CIDSystemInfo")).and_then(|info| document.get(&info, "Ordering")), Some(Value::Text(order)) if order == b"Korea1");
        let encoding = if wide && name.starts_with("KSC") {
            Encoding::Korean
        } else if !table.is_empty() {
            Encoding::Table(table)
        } else if !wide {
            Encoding::Latin
        } else if name.contains("UCS2") || name.contains("UTF16") || document.get(dict, "ToUnicode").is_some_and(|table| table.is("Identity-H")) {
            Encoding::Unicode
        } else if korean() {
            Encoding::KoreanNumbers
        } else {
            Encoding::Unknown
        };
        // 대응표에 없는 글자를 영문으로 읽어도 되는지. 글자 순서를 따로 정한 글꼴이면 엉뚱한 글자가 된다.
        let latin = !wide && dict.entry("Encoding").is_some();
        let mut font = Font { encoding, wide, latin, widths: HashMap::new(), width: 0.5 };
        if let Some(child) = child.filter(|_| wide) {
            font.wide_widths(document, &child);
        } else {
            // Type3 글꼴은 폭의 단위를 스스로 정한다.
            let unit = document.list(dict, "FontMatrix").first().and_then(Value::number).unwrap_or(0.001);
            let first = document.get(dict, "FirstChar").and_then(|first| first.number()).unwrap_or(0.0) as u32;
            for (code, width) in document.list(dict, "Widths").iter().take(256).enumerate() {
                font.widths.insert(first.saturating_add(code as u32), document.resolve(width).number().unwrap_or(0.0) * unit);
            }
        }
        font
    }

    // 2바이트 글꼴의 폭 목록(W)을 읽는다. "처음 [폭…]"과 "처음 끝 폭" 두 가지로 적혀 있다.
    fn wide_widths(&mut self, document: &Document, child: &Value) {
        self.width = document.get(child, "DW").and_then(|width| width.number()).unwrap_or(1000.0) / 1000.0;
        // 코드가 글꼴 안의 번호가 아닌 글꼴은 폭 목록을 바로 찾을 수 없어 한글 1, 영문 0.5로 본다.
        if matches!(self.encoding, Encoding::Unicode | Encoding::Korean) {
            return;
        }
        let list = document.list(child, "W");
        let mut at = 0;
        while let (Some(first), Some(next)) = (list.get(at).and_then(Value::number), list.get(at + 1)) {
            let first = first as u32;
            match document.resolve(next) {
                Value::List(widths) => {
                    for (code, width) in widths.iter().enumerate() {
                        self.widths.insert(first.saturating_add(code as u32), width.number().unwrap_or(0.0) / 1000.0);
                    }
                    at += 2;
                }
                last => {
                    let width = list.get(at + 2).and_then(Value::number).unwrap_or(0.0) / 1000.0;
                    let last = last.number().unwrap_or(0.0) as u32;
                    // 글자마다 다른 폭이 아니라 넓은 범위를 한꺼번에 적은 것이면 기본 폭으로 삼는다.
                    if last.saturating_sub(first) > 30_000 {
                        self.width = width;
                    } else {
                        self.widths.extend((first..=last).map(|code| (code, width)));
                    }
                    at += 3;
                }
            }
            if self.widths.len() > MAX_CODES {
                break;
            }
        }
    }

    // 글자열을 유니코드로 바꾸고 폭을 더한다.
    fn read(&self, bytes: &[u8]) -> Shown {
        let mut shown = Shown::default();
        if let Encoding::Korean = self.encoding {
            shown.text = crate::content::cp949(bytes).unwrap_or_default();
            shown.count = shown.text.chars().count();
            shown.width = shown.text.chars().map(|letter| if letter.is_ascii() { 0.5 } else { 1.0 }).sum();
            return shown;
        }
        let latin = |number: u32| if matches!(number, 0x20..=0x7e | 0xa1..=0xff) { number as u8 as char } else { ' ' };
        let mut korean = vec![];
        for code in bytes.chunks(if self.wide { 2 } else { 1 }) {
            let number = code.iter().fold(0u32, |sum, byte| sum << 8 | u32::from(*byte));
            shown.count += 1;
            shown.spaces += usize::from(!self.wide && number == 32);
            shown.width += self.widths.get(&number).copied().unwrap_or(self.width);
            match &self.encoding {
                Encoding::Table(table) => match table.get(&number) {
                    Some(text) => shown.text.push_str(text),
                    None if self.latin => shown.text.push(latin(number)),
                    None => {}
                },
                Encoding::Latin => shown.text.push(latin(number)),
                Encoding::KoreanNumbers => korean.extend(korean_bytes(number)),
                Encoding::Unicode => {
                    shown.text.push_str(&utf16(code));
                    if number < 0x80 {
                        shown.width -= self.width - 0.5;
                    }
                }
                Encoding::Korean | Encoding::Unknown => {}
            }
        }
        if !korean.is_empty() {
            shown.text = crate::content::cp949(&korean).unwrap_or_default();
        }
        shown
    }
}

// 글꼴의 유니코드 표(ToUnicode)를 읽는다. 글자 하나씩(bfchar) 또는 범위(bfrange)로 적혀 있다.
fn unicode_table(bytes: &[u8]) -> HashMap<u32, String> {
    let number = |bytes: &[u8]| bytes.iter().fold(0u32, |sum, byte| sum << 8 | u32::from(*byte));
    let mut table = HashMap::new();
    let mut reader = Reader::new(bytes, 0);
    let mut items = vec![];
    let mut left = MAX_CODES;
    while let Some(value) = reader.next(0) {
        let Value::Word(word) = value else {
            items.push(value);
            continue;
        };
        if word == b"endbfchar" {
            for pair in items.chunks_exact(2) {
                if let [Value::Text(code), Value::Text(text)] = pair {
                    table.insert(number(code), utf16(text));
                }
            }
        } else if word == b"endbfrange" {
            for range in items.chunks_exact(3) {
                let [Value::Text(first), Value::Text(last), text] = range else { continue };
                let (first, last) = (number(first), number(last));
                let size = last.saturating_sub(first) as usize + 1;
                if last < first || size > left {
                    continue;
                }
                left -= size;
                match text {
                    Value::List(texts) => {
                        for (step, text) in texts.iter().take(size).enumerate() {
                            if let Value::Text(text) = text {
                                table.insert(first.wrapping_add(step as u32), utf16(text));
                            }
                        }
                    }
                    // 첫 글자만 적혀 있으면 마지막 자리를 하나씩 올린다.
                    Value::Text(text) if text.len() >= 2 => {
                        let (head, tail) = text.split_at(text.len() - 2);
                        let tail = u16::from_be_bytes([tail[0], tail[1]]);
                        for step in 0..size {
                            table.insert(first.wrapping_add(step as u32), utf16(&[head, &tail.wrapping_add(step as u16).to_be_bytes()[..]].concat()));
                        }
                    }
                    _ => {}
                }
            }
        }
        items.clear();
    }
    table
}

// 좌표 변환 [a b c d e f]
type Matrix = [f64; 6];
const IDENTITY: Matrix = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];

// first를 적용한 다음 second를 적용하는 변환
fn combine(first: Matrix, second: Matrix) -> Matrix {
    let [a, b, c, d, e, f] = second;
    let turn = |x: f64, y: f64| (x * a + y * c, x * b + y * d);
    let ((xx, xy), (yx, yy), (x, y)) = (turn(first[0], first[1]), turn(first[2], first[3]), turn(first[4], first[5]));
    [xx, xy, yx, yy, x + e, y + f]
}

// 옆으로 x, 위로 y만큼 옮기는 변환
fn shift(x: f64, y: f64) -> Matrix {
    [1.0, 0.0, 0.0, 1.0, x, y]
}

// 글자를 놓는 상태. q로 저장하고 Q로 되돌린다.
#[derive(Clone)]
struct State {
    page: Matrix,
    font: Option<Rc<Font>>,
    size: f64,
    // 글자 사이, 낱말 사이에 더하는 간격과 가로 늘임
    letter_gap: f64,
    word_gap: f64,
    stretch: f64,
    // 줄 간격
    leading: f64,
}

// 한 줄의 글과 자리(쪽 좌표): 처음과 끝의 x, 높이 y, 글자 크기
struct Line {
    text: String,
    from: f64,
    to: f64,
    y: f64,
    size: f64,
}

// 쪽의 줄들을 이어 out에 적는다. 낱말 중간에서 나뉜 한글 줄은 붙이고 나머지는 줄을 바꾼다.
// 한글 문서는 줄 끝에서 낱말이 자주 잘리는데, 낱말 사이에서 나뉜 줄에는 끝에 빈칸이 남아 있어 구별할 수 있다.
fn join_lines(lines: &[Line], out: &mut String) {
    let hangul = |letter: Option<char>| letter.is_some_and(|letter| ('가'..='힣').contains(&letter));
    for (at, line) in lines.iter().enumerate() {
        out.push_str(&line.text);
        let broken = lines.get(at + 1).is_some_and(|next| {
            let last = line.text.chars().next_back();
            let same = |other: &Line| (other.size - line.size).abs() < line.size * 0.05;
            hangul(next.text.chars().next())
                && (hangul(last) || last.is_some_and(|letter| letter.is_ascii_alphanumeric()))
                && same(next)
                && (0.0..line.size * 2.5).contains(&(line.y - next.y))
                && next.from < line.to
                // 글이 줄 끝까지 찼는지 본다. 제목이나 문단의 마지막 줄은 짧다.
                && line.to - line.from > line.size * 15.0
                && lines.iter().all(|other| !same(other) || other.to < line.to + line.size * 1.5)
        });
        if !broken {
            out.push('\n');
        }
    }
}

// 쪽을 차례로 읽으며 모은 글
struct Extractor<'a> {
    document: &'a Document<'a>,
    fonts: HashMap<u32, Rc<Font>>,
    // 지금 쪽의 줄들과 모은 글의 크기
    lines: Vec<Line>,
    size: usize,
    limit: usize,
    steps: usize,
    // 마지막 글자열이 끝난 자리(쪽 좌표)
    end: Option<(f64, f64)>,
}

impl<'a> Extractor<'a> {
    // 자원 사전에서 글꼴을 찾는다. 같은 글꼴은 한 번만 읽는다.
    fn font(&mut self, resources: &Value<'a>, name: &Value) -> Option<Rc<Font>> {
        let Value::Name(name) = name else { return None };
        let fonts = self.document.get(resources, "Font")?;
        let font = fonts.entry(std::str::from_utf8(name).ok()?)?;
        if let Value::Reference(number) = font {
            if let Some(known) = self.fonts.get(number) {
                return Some(known.clone());
            }
        }
        self.steps += 1000;
        let loaded = Rc::new(Font::load(self.document, &self.document.resolve(font)));
        if let Value::Reference(number) = font {
            self.fonts.insert(*number, loaded.clone());
        }
        Some(loaded)
    }

    // 글자열 하나를 적고 글자 자리를 옮긴다. 앞 글과의 거리로 줄 나눔과 띄어쓰기를 정한다.
    fn show(&mut self, bytes: &[u8], state: &State, text: &mut Matrix, marks: &mut [Option<String>]) {
        let Some(font) = &state.font else { return };
        let mut shown = font.read(bytes);
        let start = combine(*text, state.page);
        let advance = (shown.width * state.size + shown.count as f64 * state.letter_gap + shown.spaces as f64 * state.word_gap) * state.stretch;
        *text = combine(shift(advance, 0.0), *text);
        let end = combine(*text, state.page);
        // 원래 글이 따로 적혀 있으면 구간에서 한 번만 그 글을 쓴다.
        if let Some(actual) = marks.iter_mut().rev().find_map(Option::as_mut) {
            shown.text = std::mem::take(actual);
        }
        let size = state.size.abs() * start[2].hypot(start[3]);
        self.size += shown.text.len();
        // 글이 나아가는 방향으로 떨어진 거리와 그 옆으로 벗어난 거리
        let (right, up) = (start[0] * state.size, start[1] * state.size);
        let length = right.hypot(up).max(f64::MIN_POSITIVE);
        let distance = self.end.map(|(x, y)| (start[4] - x, start[5] - y)).map(|(dx, dy)| ((dx * right + dy * up) / length, ((dy * right - dx * up) / length).abs()));
        self.end = Some((end[4], end[5]));
        match (self.lines.last_mut(), distance) {
            (Some(line), Some((along, aside))) if aside <= size.max(line.size) * 0.5 => {
                let letter = size.max(line.size);
                if !shown.text.is_empty() && (along > letter * 0.15 || along < letter * -0.5) {
                    line.text.push(' ');
                }
                line.text.push_str(&shown.text);
                line.to = end[4];
            }
            _ => self.lines.push(Line { text: shown.text, from: start[4], to: end[4], y: start[5], size }),
        }
    }

    // 내용 스트림 하나를 읽는다. 양식(XObject)은 그 자리에서 이어 읽는다.
    fn run(&mut self, bytes: &[u8], resources: &Value<'a>, mut state: State, depth: usize) {
        let mut saved: Vec<State> = vec![];
        let mut operands: Vec<Value> = vec![];
        // 줄 처음과 지금 글자의 자리
        let (mut line, mut text) = (IDENTITY, IDENTITY);
        // 열려 있는 구간(BDC…EMC)에 적힌 원래 글(ActualText)
        let mut marks: Vec<Option<String>> = vec![];
        let mut reader = Reader::new(bytes, 0);
        while let Some(value) = reader.next(0) {
            self.steps += 1;
            if self.steps > MAX_STEPS || self.size >= self.limit {
                return;
            }
            let Value::Word(operator) = value else {
                operands.push(value);
                continue;
            };
            let number = |at: usize| operands.get(at).and_then(Value::number).unwrap_or(0.0);
            let matrix = || [number(0), number(1), number(2), number(3), number(4), number(5)];
            match operator {
                b"q" if saved.len() < 1000 => saved.push(state.clone()),
                b"Q" => state = saved.pop().unwrap_or(state),
                b"cm" => state.page = combine(matrix(), state.page),
                b"BT" => (line, text) = (IDENTITY, IDENTITY),
                b"Tf" => {
                    state.size = number(1);
                    state.font = operands.first().and_then(|name| self.font(resources, name));
                }
                b"Tc" => state.letter_gap = number(0),
                b"Tw" => state.word_gap = number(0),
                b"Tz" => state.stretch = number(0) / 100.0,
                b"TL" => state.leading = number(0),
                b"Tm" => (line, text) = (matrix(), matrix()),
                b"Td" | b"TD" => {
                    if operator == b"TD" {
                        state.leading = -number(1);
                    }
                    line = combine(shift(number(0), number(1)), line);
                    text = line;
                }
                b"T*" | b"'" | b"\"" => {
                    if operator == b"\"" {
                        (state.word_gap, state.letter_gap) = (number(0), number(1));
                    }
                    line = combine(shift(0.0, -state.leading), line);
                    text = line;
                    if let Some(Value::Text(bytes)) = operands.last() {
                        self.show(bytes, &state, &mut text, &mut marks);
                    }
                }
                b"Tj" => {
                    if let Some(Value::Text(bytes)) = operands.last() {
                        self.show(bytes, &state, &mut text, &mut marks);
                    }
                }
                b"TJ" => {
                    if let Some(Value::List(items)) = operands.last() {
                        for item in items {
                            match item {
                                Value::Text(bytes) => self.show(bytes, &state, &mut text, &mut marks),
                                Value::Number(back) => text = combine(shift(-back / 1000.0 * state.size * state.stretch, 0.0), text),
                                _ => {}
                            }
                        }
                    }
                }
                b"BMC" | b"BDC" => marks.push(match operands.last().and_then(|mark| mark.entry("ActualText")) {
                    Some(Value::Text(actual)) => Some(description(actual)),
                    _ => None,
                }),
                b"EMC" => {
                    marks.pop();
                }
                b"Do" if depth < MAX_FORMS => {
                    if let Some(Value::Name(name)) = operands.last() {
                        self.form(name, resources, &state, depth);
                    }
                }
                // 내용에 바로 넣은 그림은 끝(EI)까지 건너뛴다.
                b"ID" => {
                    while let Some(end) = find(bytes, b"EI", reader.at) {
                        reader.at = end + 2;
                        if space(bytes[end - 1]) && bytes.get(end + 2).is_none_or(|byte| space(*byte)) {
                            break;
                        }
                    }
                }
                _ => {}
            }
            operands.clear();
        }
    }

    // 다른 곳에 따로 적어 둔 내용(양식)을 지금 자리에서 읽는다. 그림이면 지나간다.
    fn form(&mut self, name: &[u8], resources: &Value<'a>, state: &State, depth: usize) {
        let Some(forms) = self.document.get(resources, "XObject") else { return };
        let Some(form) = std::str::from_utf8(name).ok().and_then(|name| forms.entry(name)) else { return };
        let dict = self.document.resolve(form);
        if !dict.entry("Subtype").is_some_and(|kind| kind.is("Form")) {
            return;
        }
        let Some(bytes) = self.document.stream(form) else { return };
        let mut state = state.clone();
        let matrix = self.document.list(&dict, "Matrix");
        if let [a, b, c, d, e, f] = matrix[..].iter().map(|value| value.number().unwrap_or(0.0)).collect::<Vec<_>>()[..] {
            state.page = combine([a, b, c, d, e, f], state.page);
        }
        let own = self.document.get(&dict, "Resources").unwrap_or_else(|| resources.clone());
        self.run(&bytes, &own, state, depth + 1);
    }
}

// PDF 파일 바이트에서 본문 글자를 limit 바이트까지 뽑는다. 암호가 걸렸으면 오류를 돌려준다.
pub fn extract(data: &[u8], limit: usize) -> Result<String, String> {
    if find(&data[..data.len().min(1024)], b"%PDF", 0).is_none() {
        return Err("PDF 형식이 아닙니다.".into());
    }
    let document = Document::open(data);
    let mut extractor = Extractor { document: &document, fonts: HashMap::new(), lines: vec![], size: 0, limit, steps: 0, end: None };
    let state = State { page: IDENTITY, font: None, size: 1.0, letter_gap: 0.0, word_gap: 0.0, stretch: 1.0, leading: 0.0 };
    let mut out = String::new();
    for (page, resources) in document.pages() {
        extractor.run(&document.contents(&page), &resources.unwrap_or(Value::Dict(vec![])), state.clone(), 0);
        join_lines(&extractor.lines, &mut out);
        extractor.lines.clear();
        extractor.end = None;
        if extractor.size >= limit || extractor.steps > MAX_STEPS {
            break;
        }
    }
    if out.trim().is_empty() && find(data, b"/Encrypt", 0).is_some() {
        return Err("암호나 사용 제한이 걸린 PDF라서 글을 읽을 수 없습니다.".into());
    }
    // 붙여 쓴 영문 글자(ﬁ 등)를 따로 쓴 글자로 바꿔 검색어와 맞춘다.
    for (joined, letters) in [("ﬀ", "ff"), ("ﬁ", "fi"), ("ﬂ", "fl"), ("ﬃ", "ffi"), ("ﬄ", "ffl")] {
        if out.contains(joined) {
            out = out.replace(joined, letters);
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::{write::ZlibEncoder, Compression};
    use std::io::Write;

    // 시험용 PDF: 압축한 내용 스트림 + 2바이트 글꼴(ToUnicode로 한글)
    fn sample() -> Vec<u8> {
        let content = b"BT /F1 12 Tf 72 700 Td <00010002> Tj ( report) Tj ET BT /F2 10 Tf [(Hello) -300 (World)] TJ ET";
        let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
        encoder.write_all(content).unwrap();
        let compressed = encoder.finish().unwrap();
        let cmap = b"/CIDInit /ProcSet findresource begin 12 dict begin begincmap\n1 begincodespacerange <0000> <FFFF> endcodespacerange\n2 beginbfchar\n<0001> <BCF4>\n<0002> <ACE0>\nendbfchar\nendcmap";
        let mut pdf = b"%PDF-1.7\n".to_vec();
        pdf.extend(b"1 0 obj << /Type /Catalog /Pages 2 0 R >> endobj\n");
        pdf.extend(b"2 0 obj << /Type /Pages /Kids [3 0 R] /Count 1 /Resources << /Font << /F1 5 0 R /F2 7 0 R >> >> >> endobj\n");
        pdf.extend(format!("3 0 obj << /Type /Page /Parent 2 0 R /Contents 4 0 R >> endobj\n4 0 obj << /Length {} /Filter /FlateDecode >>\nstream\n", compressed.len()).as_bytes());
        pdf.extend(&compressed);
        pdf.extend(b"\nendstream\nendobj\n");
        pdf.extend(b"5 0 obj << /Type /Font /Subtype /Type0 /ToUnicode 6 0 R >> endobj\n");
        pdf.extend(format!("6 0 obj << /Length {} >>\nstream\n", cmap.len()).as_bytes());
        pdf.extend(cmap);
        pdf.extend(b"\nendstream\nendobj\n7 0 obj << /Type /Font /Subtype /Type1 /BaseFont /Helvetica >> endobj\ntrailer << /Root 1 0 R >>\n%%EOF");
        pdf
    }

    #[test]
    fn extracts_unicode_and_plain_text() {
        let text = extract(&sample(), 10_000).unwrap();
        assert!(text.contains("보고"), "{text:?}");
        assert!(text.contains("Hello World"), "{text:?}");
    }

    // 시험 글꼴에 든 글자. 글자의 순번(1부터)이 글자 코드다.
    const LETTERS: &str = "계약해지위금은의조건검토서를한다을나 ";

    // 글을 시험 글꼴의 글자 코드(16진수)로 적는다.
    fn codes(text: &str) -> String {
        text.chars().map(|letter| format!("{:04X}", LETTERS.chars().position(|own| own == letter).unwrap() + 1)).collect()
    }

    // 스트림 객체 하나
    fn stream(head: &str, body: &str) -> String {
        format!("<<{head}/Length {}>>\nstream\n{body}\nendstream", body.len())
    }

    // 객체들에 차례로 번호를 붙여 파일로 만든다.
    fn pdf(objects: &[String]) -> Vec<u8> {
        let mut pdf = b"%PDF-1.7\n".to_vec();
        for (at, object) in objects.iter().enumerate() {
            pdf.extend(format!("{} 0 obj\n{object}\nendobj\n", at + 1).bytes());
        }
        pdf
    }

    // 쪽 하나짜리 문서의 글. F1은 유니코드 표가 있는 한글, F2는 영문, F3은 받은 글꼴이다.
    fn page(content: &str, third: &str) -> String {
        let table: String = LETTERS.encode_utf16().enumerate().map(|(at, letter)| format!("<{:04X}> <{letter:04X}>\n", at + 1)).collect();
        let text = extract(
            &pdf(&[
                "<</Type/Catalog/Pages 2 0 R>>".into(),
                "<</Type/Pages/Kids[3 0 R]/Count 1>>".into(),
                // 워드처럼 다른 사전의 Type이 앞에 오고 글꼴 목록을 붙여 적는다.
                "<</Group<</Type/Group/S/Transparency>>/Type/Page/Parent 2 0 R/Resources<</Font<</F1 5 0 R/F2 7 0 R/F3 8 0 R>>>>/Contents 4 0 R>>".into(),
                stream("", content),
                "<</Type/Font/Subtype/Type0/Encoding/Identity-H/DescendantFonts[9 0 R]/ToUnicode 6 0 R>>".into(),
                stream("", &format!("begincmap\n{} beginbfchar\n{table}endbfchar\nendcmap", LETTERS.chars().count())),
                format!("<</Type/Font/Subtype/TrueType/Encoding/WinAnsiEncoding/FirstChar 32/Widths[{}]>>", "500 ".repeat(95)),
                third.into(),
                "<</Type/Font/Subtype/CIDFontType2/DW 1000/W[19[300]]>>".into(),
            ]),
            10_000,
        );
        text.unwrap().trim().to_owned()
    }

    // 한글 글꼴로 (x, y)에 적는 글 한 줄
    fn line(text: &str, x: usize, y: usize) -> String {
        format!("BT /F1 10 Tf 1 0 0 1 {x} {y} Tm <{}> Tj ET\n", codes(text))
    }

    #[test]
    fn follows_where_letters_are_placed() {
        // 워드: 글꼴을 바꿔 가며 이어 쓰고, 글자 사이를 조금씩 조절한다.
        let word = format!("BT /F1 10 Tf 1 0 0 1 72 700 Tm [<{}>-20<{}>] TJ ET BT /F2 10 Tf 1 0 0 1 102.4 700 Tm (2026) Tj ET {}", codes("계"), codes("약서"), line("검토", 130, 700));
        assert_eq!(page(&word, "null"), "계약서2026 검토");
        // 크롬: 위아래를 뒤집은 좌표에서 글자마다 자리를 옮긴다. 낱말 사이는 자리로만 띄운다.
        let mut chrome = String::from("1 0 0 -1 0 800 cm BT /F1 10 Tf 1 0 0 -1 40 100 Tm ");
        for (text, step) in [("위", 10), ("약", 10), ("금", 14), ("조", 10), ("건", 10)] {
            chrome += &format!("<{}> Tj {step} 0 Td ", codes(text));
        }
        chrome += &format!("ET BT /F1 10 Tf 1 0 0 -1 40 120 Tm <{}> Tj ET", codes("해지"));
        assert_eq!(page(&chrome, "null"), "위약금 조건\n해지");
        // 한컴: 글자마다 좌표를 새로 정한다. 빈칸은 폭이 좁은 글자로 적는다.
        let hancom: String = [("계", 50), ("약", 60), (" ", 70), ("해", 73), ("지", 83)].iter().map(|(letter, x)| format!("q 1 0 0 1 {x} 500 cm BT /F1 10 Tf 1 0 0 1 0 0 Tm <{}> Tj ET Q ", codes(letter))).collect();
        assert_eq!(page(&hancom, "null"), "계약 해지");
        // 맥: 띄어쓰기를 원래 글(ActualText)로만 적는다.
        let mac = format!("BT /F1 10 Tf 1 0 0 1 72 700 Tm <{}> Tj /Span<</ActualText<FEFF0020>>>BDC <{}> Tj EMC <{}> Tj ET", codes("계약"), codes("나"), codes("해지"));
        assert_eq!(page(&mac, "null"), "계약 해지");
        // 세로로 돌려 적은 글도 나아가는 방향으로 잇는다.
        let turned = format!("BT /F1 10 Tf 0 1 -1 0 300 100 Tm <{}> Tj ET BT /F1 10 Tf 0 1 -1 0 300 120 Tm <{}> Tj ET", codes("계약"), codes("해지"));
        assert_eq!(page(&turned, "null"), "계약해지");
    }

    #[test]
    fn joins_words_broken_at_the_end_of_a_line() {
        // 줄 끝에서 잘린 낱말은 잇고, 빈칸으로 끝난 줄과 짧은 줄(문단의 끝)은 나눈다.
        let lines = ["계약의 해지 조건은 계약서의 조건을한다 위약", "금은 계약의 조건을 검토한다 계약서의 조건 ", "검토를한다", "계약해지"];
        let content: String = lines.iter().zip([700, 685, 670, 655]).map(|(text, y)| line(text, 72, y)).collect();
        assert_eq!(page(&content, "null"), "계약의 해지 조건은 계약서의 조건을한다 위약금은 계약의 조건을 검토한다 계약서의 조건 \n검토를한다\n계약해지");
        // 옆 칸이나 멀리 떨어진 줄은 잇지 않는다.
        for (x, y) in [(500, 685), (72, 600)] {
            assert_eq!(page(&(line(lines[0], 72, 700) + &line("계약해지", x, y)), "null"), format!("{}\n계약해지", lines[0]));
        }
    }

    // 글자 번호 하나를 글자로 바꾼 값
    fn korean(number: u32) -> String {
        crate::content::cp949(&korean_bytes(number)).unwrap()
    }

    #[test]
    fn reads_korean_fonts_without_a_unicode_table() {
        let font = |encoding: &str, order: &str| format!("<</Type/Font/Subtype/Type0/Encoding/{encoding}/DescendantFonts[<</Type/Font/Subtype/CIDFontType0/CIDSystemInfo<</Registry(Adobe)/Ordering({order})/Supplement 2>>>>]>>");
        let show = |hex: &str| format!("BT /F3 10 Tf 72 700 Td <{hex}> Tj ET");
        assert_eq!(page(&show("ACC4C57D00200041"), &font("UniKS-UCS2-H", "Korea1")), "계약 A");
        // 어느 글자인지 알 수 없는 글꼴은 엉뚱한 글자를 적지 않는다.
        assert_eq!(page(&show("0041"), &font("Identity-H", "Identity")), "");
        // 완성형은 운영체제의 변환기로 읽는다.
        if cfg!(any(windows, target_os = "macos")) {
            assert_eq!(page(&show("B0E8BEE020C7D8C1F6"), &font("KSCms-UHC-H", "Korea1")), "계약 해지");
            // 글자 번호: 완성형의 처음과 끝, 빈칸, 확장 완성형의 앞쪽과 뒤쪽, 영문
            let numbers: String = [1086, 3435, 1, 9333, 15029, 34].map(|number: u32| format!("{number:04X}")).concat();
            assert_eq!(page(&show(&numbers), &font("Identity-H", "Korea1")), "가힝 갂좥A");
            let letters: HashSet<String> = (1086..=3435).chain(9333..=18154).map(korean).collect();
            assert!(('가'..='힣').all(|letter| letters.contains(&letter.to_string())), "모든 한글에 번호가 있다");
        }
    }

    #[test]
    fn reads_every_way_apps_store_the_content() {
        let squeeze = |text: &str| {
            let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
            encoder.write_all(text.as_bytes()).unwrap();
            encoder.finish().unwrap()
        };
        let text = "BT /F1 10 Tf 72 700 Td (Contract 2026) Tj ET";
        let hex: String = squeeze(text).iter().map(|byte| format!("{byte:02x}")).collect();
        let head = ["<</Type/Catalog/Pages 2 0 R>>".to_owned(), "<</Type/Pages/Kids[3 0 R]/Resources<</Font<</F1 5 0 R>>>>>>".into(), "<</Type/Page/Contents 4 0 R>>".into()];
        let font = "<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>".to_owned();
        for (name, body) in [
            ("두 번 바꾼 내용", format!("<</Filter[/ASCIIHexDecode/FlateDecode]/Length {}>>stream\n{hex}>\nendstream", hex.len() + 1)),
            ("다른 객체에 적은 길이", format!("<</Length 6 0 R>>stream\r\n{text}\r\nendstream")),
            ("틀린 길이", format!("<</Length 7>>stream\n{text}\nendstream")),
            ("ASCII85", "<</Filter/ASCII85Decode/Length 58>>stream\n6<#'\\7PQ#?0Ha>,+?)%u2_Zp.<+I+\"6Z6jaEa`I\"+>PW+2CTbJC*5rE~>\nendstream".into()),
            ("여러 스트림", "null".into()),
        ] {
            let mut objects = head.to_vec();
            objects.extend([body, font.clone(), text.len().to_string()]);
            if name == "여러 스트림" {
                // 글자열은 스트림 하나 안에서 끝나지만 명령은 다음 스트림으로 이어질 수 있다.
                objects[2] = "<</Type/Page/Contents[7 0 R 8 0 R]>>".into();
                objects.extend([stream("", "BT /F1 10 Tf 72 700 Td (Contract 2026)"), stream("", "Tj ET")]);
            }
            assert_eq!(extract(&pdf(&objects), 1000).unwrap().trim(), "Contract 2026", "{name}");
        }
        // 작은 객체를 한데 묶어 압축한 파일(객체 스트림)
        let (pages, page) = (&head[1], &head[2]);
        let places = format!("2 0 3 {} 5 {} ", pages.len() + 1, pages.len() + page.len() + 2);
        let mut file = format!("%PDF-1.7\n1 0 obj{}endobj 4 0 obj{}endobj 6 0 obj<</Type/ObjStm/N 3/First {}/Filter/FlateDecode>>stream\n", head[0], stream("", text), places.len()).into_bytes();
        file.extend(squeeze(&format!("{places}{pages}\n{page}\n{font}")));
        file.extend(b"\nendstream endobj");
        assert_eq!(extract(&file, 1000).unwrap().trim(), "Contract 2026");
        // 쪽 나무가 끊어진 파일은 쪽을 번호 순서로 읽는다.
        let lost = pdf(&["null".into(), "null".into(), "<</Type/Page/Contents 4 0 R/Resources<</Font<</F1 5 0 R>>>>>>".into(), stream("", text), font]);
        assert_eq!(extract(&lost, 1000).unwrap().trim(), "Contract 2026");
        assert!(extract(b"PK\x03\x04", 1000).is_err());
    }

    #[test]
    fn locked_or_damaged_files_never_stop_the_index() {
        let locked = pdf(&["<</Type/Catalog/Pages 2 0 R/Encrypt 3 0 R>>".into(), "<</Type/Pages/Kids[]>>".into()]);
        assert!(extract(&locked, 1000).unwrap_err().contains("암호"));
        // 아무 데서나 자르고 바이트를 바꿔도 끝까지 돈다.
        let whole = sample();
        for end in 0..whole.len() {
            let _ = extract(&whole[..end], 1000);
        }
        let mut seed = 7u32;
        for _ in 0..3000 {
            let mut broken = whole.clone();
            for _ in 0..4 {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let at = (seed >> 8) as usize % broken.len();
                broken[at] = b"<>[]()/%0 9RjTd\n\xff"[(seed >> 3) as usize % 17];
            }
            let _ = extract(&broken, 1000);
        }
    }
}
