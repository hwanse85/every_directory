// PDF에서 본문 글자를 뽑는다(본문 검색용). 페이지 내용의 글자 연산자를 읽고, 글꼴 표로 글자 코드를 유니코드로 바꾼다.
// 글자가 놓인 자리를 따라가 이어진 글자는 붙이고, 떨어진 글은 띄우고, 다른 줄은 나눈다. 그림·OCR·암호는 다루지 않는다.
use flate2::read::ZlibDecoder;
use std::{
    borrow::Cow,
    cell::{Cell, RefCell},
    collections::{BTreeMap, HashMap, HashSet},
    io::Read,
    ops::Range,
    rc::Rc,
};

// 압축을 푼 내용의 최대 크기
const MAX_STREAM: usize = 32 * 1024 * 1024;
// 겹친 목록·사전과 겹친 양식(XObject)의 최대 깊이
const MAX_DEPTH: usize = 24;
const MAX_FORMS: usize = 8;
// 아래는 망가지거나 일부러 꾸민 파일에서 멈추거나 메모리를 다 쓰지 않게 하는 한도다.
// 값 하나에 든 값의 수, 글꼴의 유니코드 표 하나의 바이트, 객체의 수
const MAX_ITEMS: usize = 200_000;
const MAX_TABLE: usize = 4 * 1024 * 1024;
const MAX_OBJECTS: usize = 2_000_000;
// 문서 하나의 쪽 내용에서 읽을 값의 수, 객체·글꼴을 읽고 압축을 풀 바이트의 합
const MAX_STEPS: usize = 20_000_000;
const MAX_WORK: usize = 256 * 1024 * 1024;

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
    // 지금 읽는 값 안에서 더 읽을 수 있는 값의 수
    left: usize,
}

impl<'a> Reader<'a> {
    fn new(data: &'a [u8], at: usize) -> Self {
        Reader { data, at, left: MAX_ITEMS }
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
        self.left = if depth == 0 { MAX_ITEMS } else { self.left.saturating_sub(1) };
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
        while depth < MAX_DEPTH && self.left > 0 {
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

// 객체 하나가 적힌 자리
struct Place {
    // 0이면 파일, 아니면 packed의 순번
    source: usize,
    // 그 안의 처음과 끝. 끝은 다음 객체가 시작하는 자리라서 닫히지 않은 목록도 거기서 멈춘다.
    start: usize,
    end: usize,
    // 파일에 적힌 순서. 고쳐서 덧붙여 저장한 파일은 뒤에 있는 것이 새것이다.
    order: usize,
}

// 파일 안의 객체들. 값은 필요할 때 자리로 가서 읽는다.
struct Document<'a> {
    data: &'a [u8],
    // 객체 스트림(ObjStm)의 압축을 푼 내용
    packed: Vec<Vec<u8>>,
    places: HashMap<u32, Place>,
    // 앞으로 더 읽거나 압축을 풀 수 있는 바이트
    left: Cell<usize>,
    // 파일에 적힌 그대로의 내용 → 읽은 유니코드 표
    tables: RefCell<HashMap<&'a [u8], Rc<Table>>>,
}

impl<'a> Document<'a> {
    // "번호 세대 obj"를 모두 찾는다. 파일 끝의 목차가 망가졌어도 읽을 수 있다.
    fn open(data: &'a [u8], work: usize) -> Self {
        let mut document = Document { data, packed: vec![], places: HashMap::new(), left: Cell::new(work), tables: RefCell::default() };
        let mut objects: Vec<(u32, usize)> = vec![];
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
                objects.push((number, at));
            }
        }
        for (at, (number, start)) in objects.iter().enumerate() {
            let end = objects.get(at + 1).map_or(data.len(), |next| next.1);
            document.places.insert(*number, Place { source: 0, start: *start, end, order: *start });
        }
        document.unpack();
        document
    }

    // 객체 스트림에 묶여 있는 작은 객체의 자리를 더한다.
    fn unpack(&mut self) {
        let mut groups: Vec<(usize, u32)> = self.of_type("ObjStm").iter().map(|number| (self.places[number].order, *number)).collect();
        groups.sort_unstable();
        for (order, group) in groups {
            let first = self.get(&self.object(group), "First").and_then(|first| first.number()).unwrap_or(0.0) as usize;
            let Some(bytes) = self.stream(&Value::Reference(group)) else { continue };
            let mut header = Reader::new(&bytes[..first.min(bytes.len())], 0);
            let mut objects = vec![];
            while let (Some(number), Some(offset)) = (header.next(0).and_then(|v| v.number()), header.next(0).and_then(|v| v.number())) {
                objects.push((number as u32, first.saturating_add(offset as usize)));
                if self.places.len() + objects.len() > MAX_OBJECTS {
                    break;
                }
            }
            let mut starts: Vec<usize> = objects.iter().map(|object| object.1).collect();
            starts.sort_unstable();
            self.packed.push(bytes);
            for (number, start) in objects {
                if self.places.get(&number).is_none_or(|place| place.order < order) {
                    let next = starts.partition_point(|other| *other < start) + 1;
                    self.places.insert(number, Place { source: self.packed.len(), start, end: starts.get(next).copied().unwrap_or(usize::MAX), order });
                }
            }
        }
    }

    // 읽을 양을 남은 한도에서 뺀다. 한도를 다 썼으면 false다.
    fn spend(&self, bytes: usize) -> bool {
        let left = self.left.get();
        self.left.set(left.saturating_sub(bytes));
        left > bytes
    }

    // 값 하나를 읽고 그 크기를 한도에서 뺀다. 한도를 다 썼으면 읽지 않는다.
    fn parse<'b>(&self, reader: &mut Reader<'b>) -> Option<Value<'b>> {
        let start = reader.at;
        if self.left.get() == 0 {
            return None;
        }
        reader.next(0).filter(|_| self.spend(reader.at - start))
    }

    // 객체가 적힌 바이트
    fn bytes(&self, place: &Place) -> &[u8] {
        let data = if place.source == 0 { self.data } else { &self.packed[place.source - 1] };
        data.get(place.start..place.end.min(data.len())).unwrap_or(&[])
    }

    // 객체의 값. 없는 번호는 null과 같다.
    fn object(&self, number: u32) -> Value<'_> {
        let bytes = self.places.get(&number).map_or(&[][..], |place| self.bytes(place));
        self.parse(&mut Reader::new(bytes, 0)).unwrap_or(Value::Word(b"null"))
    }

    // Type이 kind인 객체의 번호들. 값을 모두 풀어 보면 느리므로 그 이름이 적힌 객체만 본다.
    fn of_type(&self, kind: &str) -> Vec<u32> {
        let named = self.places.iter().filter(|(_, place)| find(self.bytes(place), kind.as_bytes(), 0).is_some());
        let mut numbers: Vec<u32> = named.map(|(number, _)| *number).filter(|number| self.object(*number).entry("Type").is_some_and(|value| value.is(kind))).collect();
        numbers.sort_unstable();
        numbers
    }

    // 참조면 가리키는 값을 읽는다. 바로 적힌 값은 베끼지 않는다.
    fn resolve<'v, 'b>(&'b self, value: &'v Value<'b>) -> Cow<'v, Value<'b>> {
        let mut found = Cow::Borrowed(value);
        for _ in 0..8 {
            let Value::Reference(number) = *found else { break };
            found = Cow::Owned(self.object(number));
        }
        found
    }

    // 사전에서 키의 값을 찾고, 참조면 따라간다.
    fn get<'v, 'b>(&'b self, dict: &'v Value<'b>, key: &str) -> Option<Cow<'v, Value<'b>>> {
        dict.entry(key).map(|value| self.resolve(value))
    }

    // 목록이면 그 값들을, 아니면 빈 목록을 돌려준다. 목록을 베끼므로 그 크기도 한도에서 뺀다.
    fn list<'b>(&'b self, dict: &Value<'b>, key: &str) -> Vec<Value<'b>> {
        let Some(Value::List(items)) = self.get(dict, key).map(Cow::into_owned) else { return vec![] };
        self.spend(size_of_val(&items[..]));
        items
    }

    // 스트림이 파일에서 차지하는 범위. 적힌 길이가 맞지 않으면 endstream을 찾는다.
    fn range(&self, number: u32) -> Option<Range<usize>> {
        let place = self.places.get(&number).filter(|place| place.source == 0)?;
        let object = &self.data[..place.end];
        let mut reader = Reader::new(object, place.start);
        let dict = self.parse(&mut reader)?;
        reader.skip();
        if !reader.rest().starts_with(b"stream") {
            return None;
        }
        let mut start = reader.at + 6;
        start += usize::from(self.data.get(start) == Some(&b'\r'));
        start += usize::from(self.data.get(start) == Some(&b'\n'));
        if let Some(length) = self.get(&dict, "Length").and_then(|length| length.number()) {
            let end = start.saturating_add(length as usize);
            // 내용과 endstream 사이에는 줄바꿈 정도만 있다.
            if self.data.get(end..).is_some_and(|rest| rest[..rest.len().min(16)].trim_ascii_start().starts_with(b"endstream")) {
                return Some(start..end);
            }
        }
        let start = start.min(object.len());
        Some(start..find(object, b"endstream", start).unwrap_or(object.len()))
    }

    // 스트림의 압축을 푼 내용. 그림에만 쓰는 압축이면 None이다.
    fn stream(&self, value: &Value) -> Option<Vec<u8>> {
        let Value::Reference(number) = value else { return None };
        let mut bytes = self.data[self.range(*number)?].to_vec();
        let dict = self.object(*number);
        let filters = match self.get(&dict, "Filter").map(Cow::into_owned) {
            Some(Value::List(filters)) => filters,
            Some(filter @ Value::Name(_)) => vec![filter],
            _ => vec![],
        };
        for filter in filters {
            if !self.spend(bytes.len()) {
                return None;
            }
            bytes = match self.resolve(&filter).as_ref() {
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
        self.spend(bytes.len()).then_some(bytes)
    }

    // 글꼴의 유니코드 표. 여러 문서를 합친 PDF는 쪽마다 같은 표를 따로 담고 있어, 내용이 같으면 한 번만 읽는다.
    fn table(&self, value: &Value) -> Option<Rc<Table>> {
        let Value::Reference(number) = value else { return None };
        let raw = &self.data[self.range(*number)?];
        self.spend(raw.len());
        if let Some(known) = self.tables.borrow().get(raw) {
            return Some(known.clone());
        }
        let bytes = self.stream(value)?;
        let bytes = &bytes[..bytes.len().min(MAX_TABLE)];
        // 표로 만들면 적힌 것보다 네 배쯤 커진다.
        self.spend(bytes.len() * 4);
        let table = Rc::new(unicode_table(bytes));
        self.tables.borrow_mut().insert(raw, table.clone());
        Some(table)
    }

    // 쪽과 그 쪽이 쓰는 자원을 문서 순서대로 모은다. 쪽 나무가 끊어졌으면 쪽 객체를 번호 순서로 읽는다.
    // 자원은 여러 쪽이 함께 쓰고 클 수 있어, 참조면 쪽을 읽을 때 따라간다.
    fn pages(&self) -> Vec<(Value<'_>, Option<Rc<Value<'_>>>)> {
        let mut pages = vec![];
        let mut seen = HashSet::new();
        let mut waiting: Vec<_> = self.of_type("Catalog").iter().filter_map(|number| self.object(*number).entry("Pages").cloned()).map(|root| (root, None)).collect();
        while let Some((node, inherited)) = waiting.pop() {
            if matches!(node, Value::Reference(number) if !seen.insert(number)) {
                continue;
            }
            let node = self.resolve(&node).into_owned();
            let resources = node.entry("Resources").cloned().map(Rc::new).or(inherited);
            if node.entry("Kids").is_some() {
                waiting.extend(self.list(&node, "Kids").into_iter().rev().map(|kid| (kid, resources.clone())));
            } else {
                pages.push((node, resources));
            }
        }
        if pages.is_empty() {
            pages = self.of_type("Page").iter().map(|number| self.object(*number)).map(|page| (page.clone(), page.entry("Resources").cloned().map(Rc::new))).collect();
        }
        pages
    }

    // 쪽 내용. 여러 스트림으로 나뉘어 있으면 이어 붙인다.
    fn contents(&self, page: &Value) -> Vec<u8> {
        let Some(contents) = page.entry("Contents") else { return vec![] };
        let parts = if let Value::List(parts) = self.resolve(contents).into_owned() { parts } else { vec![contents.clone()] };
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

// 글자 코드에 딸린 값. 몇 바이트로 수만 글자를 적을 수 있어 범위를 펼치지 않고 그대로 둔다.
// 처음 코드 → (끝 코드, 문서에 적힌 처음 코드, 값). 범위끼리 겹치지 않는다.
struct Codes<T>(BTreeMap<u32, (u32, u32, T)>);

impl<T: Clone> Codes<T> {
    // 범위 하나를 더한다. 앞서 적힌 범위와 겹치는 부분은 새 값으로 바뀐다.
    fn insert(&mut self, first: u32, last: u32, value: T) {
        if last < first {
            return;
        }
        while let Some((&start, _)) = self.0.range(..=last).next_back().filter(|(_, range)| range.0 >= first) {
            let Some((end, origin, old)) = self.0.remove(&start) else { break };
            if end > last {
                self.0.insert(last + 1, (end, origin, old.clone()));
            }
            if start < first {
                self.0.insert(start, (first - 1, origin, old));
            }
        }
        self.0.insert(first, (last, first, value));
    }

    // 코드의 값과, 문서에 적힌 범위에서 몇 번째인지
    fn get(&self, code: u32) -> Option<(&T, u32)> {
        let (_, (last, origin, value)) = self.0.range(..=code).next_back()?;
        (code <= *last).then(|| (value, code - origin))
    }
}

// 글꼴에 든 대응표(ToUnicode). 글은 적힌 그대로 UTF-16BE로 둔다.
type Table = Codes<Rc<[u8]>>;

// 글자 코드를 유니코드로 바꾸는 방법
enum Encoding {
    // 글꼴에 든 대응표
    Table(Rc<Table>),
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
    widths: Codes<f64>,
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
        let name = if let Some(Value::Name(name)) = document.get(dict, "Encoding").as_deref() { String::from_utf8_lossy(name).into_owned() } else { String::new() };
        let table = dict.entry("ToUnicode").and_then(|table| document.table(table));
        let children = document.list(dict, "DescendantFonts");
        let child = children.first().map(|child| document.resolve(child));
        let korean = || {
            let info = child.as_deref().and_then(|child| document.get(child, "CIDSystemInfo"));
            matches!(info.as_deref().and_then(|info| document.get(info, "Ordering")).as_deref(), Some(Value::Text(order)) if order == b"Korea1")
        };
        let encoding = if wide && name.starts_with("KSC") {
            Encoding::Korean
        } else if let Some(table) = table.filter(|table| !table.0.is_empty()) {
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
        let mut font = Font { encoding, wide, latin, widths: Codes(BTreeMap::new()), width: 0.5 };
        if let Some(child) = child.filter(|_| wide) {
            font.wide_widths(document, &child);
        } else {
            // Type3 글꼴은 폭의 단위를 스스로 정한다.
            let unit = document.list(dict, "FontMatrix").first().and_then(Value::number).unwrap_or(0.001);
            let first = document.get(dict, "FirstChar").and_then(|first| first.number()).unwrap_or(0.0) as u32;
            for (code, width) in document.list(dict, "Widths").iter().take(256).enumerate() {
                let code = first.saturating_add(code as u32);
                font.widths.insert(code, code, document.resolve(width).number().unwrap_or(0.0) * unit);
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
            match document.resolve(next).as_ref() {
                Value::List(widths) => {
                    if !document.spend(size_of_val(&widths[..])) {
                        break;
                    }
                    for (code, width) in (first..).zip(widths) {
                        self.widths.insert(code, code, width.number().unwrap_or(0.0) / 1000.0);
                    }
                    at += 2;
                }
                last => {
                    let width = list.get(at + 2).and_then(Value::number).unwrap_or(0.0) / 1000.0;
                    self.widths.insert(first, last.number().unwrap_or(0.0) as u32, width);
                    at += 3;
                }
            }
        }
    }

    // 글자열을 유니코드로 바꾸고 폭을 더한다. 글이 limit 바이트를 넘으면 멈춘다.
    fn read(&self, bytes: &[u8], limit: usize) -> Shown {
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
            if shown.text.len() > limit {
                break;
            }
            let number = code.iter().fold(0u32, |sum, byte| sum << 8 | u32::from(*byte));
            shown.count += 1;
            shown.spaces += usize::from(!self.wide && number == 32);
            shown.width += self.widths.get(number).map_or(self.width, |(width, _)| *width);
            match &self.encoding {
                Encoding::Table(table) => match table.get(number) {
                    Some((text, step)) => shown.text.push_str(&later(text, step)),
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

// UTF-16BE로 적은 첫 글에서 마지막 자리를 step만큼 올린 글
fn later(first: &[u8], step: u32) -> String {
    let Some((head, tail)) = first.split_last_chunk::<2>().filter(|_| step > 0) else { return utf16(first) };
    utf16(&[head, &u16::from_be_bytes(*tail).wrapping_add(step as u16).to_be_bytes()].concat())
}

// 글꼴의 유니코드 표(ToUnicode)를 읽는다. 글자 하나씩(bfchar) 또는 범위(bfrange)로 적혀 있다.
fn unicode_table(bytes: &[u8]) -> Table {
    let number = |bytes: &[u8]| bytes.iter().fold(0u32, |sum, byte| sum << 8 | u32::from(*byte));
    // <41>처럼 한 바이트만 적은 글도 있다.
    let letters = |text: &[u8]| -> Rc<[u8]> { if let [byte] = text { Rc::new([0, *byte]) } else { text.into() } };
    let mut table = Codes(BTreeMap::new());
    let mut reader = Reader::new(bytes, 0);
    let mut items = vec![];
    while let Some(value) = reader.next(0) {
        let Value::Word(word) = value else {
            if items.len() < MAX_ITEMS {
                items.push(value);
            }
            continue;
        };
        if word == b"endbfchar" {
            for pair in items.chunks_exact(2) {
                if let [Value::Text(code), Value::Text(text)] = pair {
                    table.insert(number(code), number(code), letters(text));
                }
            }
        } else if word == b"endbfrange" {
            for range in items.chunks_exact(3) {
                let [Value::Text(first), Value::Text(last), text] = range else { continue };
                let (first, last) = (number(first), number(last));
                match text {
                    Value::List(texts) => {
                        for (code, text) in (first..=last).zip(texts) {
                            if let Value::Text(text) = text {
                                table.insert(code, code, letters(text));
                            }
                        }
                    }
                    // 첫 글자만 적혀 있으면 마지막 자리를 하나씩 올린다.
                    Value::Text(text) if !text.is_empty() => table.insert(first, last, letters(text)),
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

// 자원 사전에서 이름으로 찾은 값과, 찾느라 살펴본 항목 수
fn named<'v, 'a>(dict: Option<&'v Value<'a>>, name: &Value) -> Option<(&'v Value<'a>, usize)> {
    let (Some(Value::Dict(items)), Value::Name(name)) = (dict, name) else { return None };
    let at = items.iter().position(|(own, _)| own == name)?;
    Some((&items[at].1, at))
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
    // 글꼴 사전에서 이름으로 글꼴을 찾는다. 같은 글꼴은 한 번만 읽는다.
    fn font(&mut self, fonts: Option<&Value<'a>>, name: &Value) -> Option<Rc<Font>> {
        let (font, looked) = named(fonts, name)?;
        self.steps += looked / 8;
        if let Value::Reference(number) = font {
            if let Some(known) = self.fonts.get(number) {
                return Some(known.clone());
            }
        }
        // 자원에 바로 적은 글꼴은 고를 때마다 다시 읽으므로 그 크기도 센다.
        self.steps += 1000 + if let Value::Dict(items) = font { items.len() } else { 0 };
        if self.document.left.get() == 0 {
            return None;
        }
        let loaded = Rc::new(Font::load(self.document, &self.document.resolve(font)));
        if let Value::Reference(number) = font {
            self.fonts.insert(*number, loaded.clone());
        }
        Some(loaded)
    }

    // 글자열 하나를 적고 글자 자리를 옮긴다. 앞 글과의 거리로 줄 나눔과 띄어쓰기를 정한다.
    fn show(&mut self, bytes: &[u8], state: &State, text: &mut Matrix, marks: &mut [Option<String>]) {
        let Some(font) = &state.font else { return };
        let mut shown = font.read(bytes, self.limit);
        self.steps += shown.count;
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
            _ => {
                // 글이 없는 줄은 쌓지 않는다.
                self.lines.pop_if(|line| line.text.is_empty());
                self.lines.push(Line { text: shown.text, from: start[4], to: end[4], y: start[5], size });
            }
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
        let document = self.document;
        let (fonts, forms) = (document.get(resources, "Font"), document.get(resources, "XObject"));
        let mut reader = Reader::new(bytes, 0);
        while let Some(value) = reader.next(0) {
            self.steps += 1;
            if self.steps > MAX_STEPS || self.size >= self.limit {
                return;
            }
            let Value::Word(operator) = value else {
                // 연산자 하나에 붙는 값은 많아야 수십 개이고, 목록과 사전은 마지막 것만 쓴다.
                if matches!(value, Value::List(_) | Value::Dict(_)) {
                    operands.clear();
                }
                if operands.len() < 100 {
                    operands.push(value);
                }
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
                    state.font = operands.first().and_then(|name| self.font(fonts.as_deref(), name));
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
                b"BMC" | b"BDC" if marks.len() < 100 => marks.push(match operands.last().and_then(|mark| mark.entry("ActualText")) {
                    Some(Value::Text(actual)) => Some(description(actual)),
                    _ => None,
                }),
                b"EMC" => {
                    marks.pop();
                }
                b"Do" if depth < MAX_FORMS => {
                    if let Some((form, looked)) = operands.last().and_then(|name| named(forms.as_deref(), name)) {
                        self.steps += looked / 8;
                        self.form(form, resources, &state, depth);
                    }
                }
                // 내용에 바로 넣은 그림은 끝(EI)까지 건너뛴다.
                b"ID" => loop {
                    let end = find(bytes, b"EI", reader.at).unwrap_or(bytes.len());
                    reader.at = end + 2;
                    if end == bytes.len() || space(bytes[end - 1]) && bytes.get(end + 2).is_none_or(|byte| space(*byte)) {
                        break;
                    }
                },
                _ => {}
            }
            operands.clear();
        }
    }

    // 다른 곳에 따로 적어 둔 내용(양식)을 지금 자리에서 읽는다. 그림이면 지나간다.
    fn form(&mut self, form: &Value<'a>, resources: &Value<'a>, state: &State, depth: usize) {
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
        let own = self.document.get(&dict, "Resources");
        self.run(&bytes, own.as_deref().unwrap_or(resources), state, depth + 1);
    }
}

// PDF 파일 바이트에서 본문 글자를 limit 바이트까지 뽑는다. 암호가 걸렸으면 오류를 돌려준다.
pub fn extract(data: &[u8], limit: usize) -> Result<String, String> {
    extract_within(data, limit, MAX_WORK)
}

// 객체를 읽고 압축을 푸는 양이 work 바이트에 이르면 그때까지 읽은 글을 돌려준다.
fn extract_within(data: &[u8], limit: usize, work: usize) -> Result<String, String> {
    if find(&data[..data.len().min(1024)], b"%PDF", 0).is_none() {
        return Err("PDF 형식이 아닙니다.".into());
    }
    let document = Document::open(data, work);
    let mut extractor = Extractor { document: &document, fonts: HashMap::new(), lines: vec![], size: 0, limit, steps: 0, end: None };
    let state = State { page: IDENTITY, font: None, size: 1.0, letter_gap: 0.0, word_gap: 0.0, stretch: 1.0, leading: 0.0 };
    let mut out = String::new();
    for (page, resources) in document.pages() {
        let resources = resources.as_deref().map(|resources| document.resolve(resources));
        extractor.run(&document.contents(&page), resources.as_deref().unwrap_or(&Value::Dict(vec![])), state.clone(), 0);
        join_lines(&extractor.lines, &mut out);
        extractor.lines.clear();
        extractor.end = None;
        if extractor.size >= limit || extractor.steps > MAX_STEPS || document.left.get() == 0 {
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

    // zlib으로 압축한다.
    fn squeeze(text: &str) -> Vec<u8> {
        let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
        encoder.write_all(text.as_bytes()).unwrap();
        encoder.finish().unwrap()
    }

    // 압축한 스트림 객체 하나
    fn squeezed(head: &str, body: &str) -> Vec<u8> {
        let body = squeeze(body);
        [format!("<<{head}/Filter/FlateDecode/Length {}>>stream\n", body.len()).as_bytes(), &body, b"\nendstream"].concat()
    }

    // 번호가 있는 객체들을 파일에 적는 모양으로 잇는다.
    fn numbered(objects: &[(u32, Vec<u8>)]) -> Vec<u8> {
        objects.iter().flat_map(|(number, body)| [format!("{number} 0 obj\n").as_bytes(), body, b"\nendobj\n"].concat()).collect()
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
        let file = numbered(&[(1, head[0].clone().into()), (4, stream("", text).into()), (6, packed(&[(2, pages), (3, page), (5, &font)]))]);
        assert_eq!(extract(&[b"%PDF-1.7\n", &file[..]].concat(), 1000).unwrap().trim(), "Contract 2026");
        // 쪽 나무가 끊어진 파일은 쪽을 번호 순서로 읽는다.
        let lost = pdf(&["null".into(), "null".into(), "<</Type/Page/Contents 4 0 R/Resources<</Font<</F1 5 0 R>>>>>>".into(), stream("", text), font]);
        assert_eq!(extract(&lost, 1000).unwrap().trim(), "Contract 2026");
        assert!(extract(b"PK\x03\x04", 1000).is_err());
    }

    // 작은 객체들을 한데 묶어 압축한 객체 스트림
    fn packed(objects: &[(u32, &str)]) -> Vec<u8> {
        let (mut places, mut body) = (String::new(), String::new());
        for (number, object) in objects {
            places += &format!("{number} {} ", body.len());
            body += &format!("{object}\n");
        }
        squeezed(&format!("/Type/ObjStm/N {}/First {}", objects.len(), places.len()), &(places + &body))
    }

    #[test]
    fn saved_again_files_show_the_newest_content() {
        // 고쳐서 덧붙여 저장하면 옛 내용이 앞에, 새 내용이 뒤에 남는다. 앞뒤가 묶음이든 아니든 새것을 읽는다.
        let content = |text: &str| stream("", &format!("BT /F1 10 Tf 72 700 Td ({text}) Tj ET")).into_bytes();
        let page = |contents: u32| format!("<</Type/Page/Resources<</Font<</F1 90 0 R>>>>/Contents {contents} 0 R>>");
        let (old, new) = ("<</Type/Pages/Kids[3 0 R]>>", "<</Type/Pages/Kids[3 0 R 8 0 R]>>");
        for (first, second) in [(false, false), (false, true), (true, false), (true, true)] {
            let part = |pack: bool, group: u32, objects: &[(u32, &str)]| {
                if pack { numbered(&[(group, packed(objects))]) } else { numbered(&objects.iter().map(|(number, object)| (*number, object.as_bytes().to_vec())).collect::<Vec<_>>()) }
            };
            let file = [
                b"%PDF-1.7\n".to_vec(),
                numbered(&[(1, "<</Type/Catalog/Pages 2 0 R>>".into()), (4, content("draft")), (90, "<</Type/Font/Subtype/Type1>>".into())]),
                part(first, 20, &[(2, old), (3, &page(4))]),
                numbered(&[(9, content("added page")), (14, content("final"))]),
                part(second, 30, &[(2, new), (3, &page(14)), (8, &page(9))]),
            ];
            assert_eq!(extract(&file.concat(), 1000).unwrap().trim(), "final\nadded page", "묶음 {first} → {second}");
        }
    }

    #[test]
    fn wide_code_ranges_are_kept_unexpanded() {
        // 수십억 글자를 가리키는 범위도 그대로 두고, 겹치면 나중에 적힌 것을 쓴다. 한 바이트로 적은 글도 읽는다.
        let table = unicode_table(b"beginbfrange <00000000> <FFFFFFFF> <0041> endbfrange beginbfchar <0003> <AC00> <0004> <42> endbfchar beginbfrange <0010> <0012> [<0031> <00320033>] <0020> <001F> <0058> endbfrange");
        let read = |code: u32| table.get(code).map(|(text, step)| later(text, step)).unwrap();
        assert_eq!([0, 2, 3, 4, 5, 0x10, 0x11, 0x12, 0x20, 0x10001].map(read), ["A", "C", "가", "B", "F", "1", "23", "S", "a", "B"]);
        // 아무렇게나 겹쳐 적어도 글자마다 차례로 덮어쓴 것과 같다.
        let (mut codes, mut plain, mut seed) = (Codes(BTreeMap::new()), [None; 64], 5u32);
        for round in 0..3000 {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let (first, last) = (seed >> 8 & 63, seed >> 16 & 63);
            codes.insert(first, last, round);
            for code in first..=last {
                plain[code as usize] = Some((round, code - first));
            }
            assert!((0..64).all(|code| codes.get(code).map(|(value, step)| (*value, step)) == plain[code as usize]), "{first}~{last}");
            if round % 40 == 0 {
                (codes, plain) = (Codes(BTreeMap::new()), [None; 64]);
            }
        }
    }

    #[test]
    fn crafted_files_stop_at_a_limit() {
        // 닫히지 않은 목록·글자열이 수만 개면 객체마다 파일 끝까지 다시 읽게 된다.
        for open in ["[", "(", "<<", "[[<<["] {
            let objects: String = (0..20_000).map(|number| format!("{number} 0 obj{open}")).collect();
            assert_eq!(extract(format!("%PDF-1.7\n{objects}").as_bytes(), 1000).unwrap(), "");
        }
        // 압축하면 작은 큰 내용을 수백 쪽이 함께 쓴다. 한도까지 읽은 글은 남기고 멈춘다.
        let mut objects = vec![
            (1, b"<</Type/Catalog/Pages 2 0 R>>".to_vec()),
            (2, format!("<</Type/Pages/Resources<</Font<</F1 5 0 R>>/XObject<</X 4 0 R>>>>/Kids[{}]>>", (0..300).map(|n| format!("{} 0 R ", 100 + n)).collect::<String>()).into_bytes()),
            (3, squeezed("", "BT /F1 10 Tf 72 700 Td (kept) Tj ET /X Do /X Do /X Do")),
            (4, squeezed("/Subtype/Form", &" ".repeat(1 << 20))),
            (5, b"<</Type/Font/Subtype/Type1>>".to_vec()),
        ];
        objects.extend((0..300).map(|n| (100 + n, b"<</Type/Page/Contents 3 0 R>>".to_vec())));
        let file = [b"%PDF-1.7\n".to_vec(), numbered(&objects)].concat();
        let count = |work: usize| extract_within(&file, 100_000, work).unwrap().matches("kept").count();
        assert_eq!((count(4 << 20), count(16 << 20)), (2, 6));
        // 큰 사전을 수만 번 가리켜도 한도까지만 읽는다. 그 앞쪽의 글은 남는다.
        let big = format!("<<{}/Length 1>>stream\n \nendstream", (0..20_000).map(|n| format!("/K{n} 1")).collect::<String>());
        let again = numbered(&[
            (1, b"<</Type/Catalog/Pages 2 0 R>>".to_vec()),
            (2, b"<</Type/Pages/Resources<</Font<</F1 5 0 R>>>>/Kids[3 0 R 4 0 R]>>".to_vec()),
            (3, b"<</Type/Page/Contents 6 0 R>>".to_vec()),
            (4, format!("<</Type/Page/Contents[{}]>>", "7 0 R ".repeat(50_000)).into_bytes()),
            (5, b"<</Type/Font/Subtype/Type1>>".to_vec()),
            (6, stream("", "BT /F1 10 Tf 72 700 Td (kept) Tj ET").into_bytes()),
            (7, big.into_bytes()),
        ]);
        assert_eq!(extract_within(&[b"%PDF-1.7\n", &again[..]].concat(), 1000, 4 << 20).unwrap().trim(), "kept");
        // 글자 하나를 긴 글로 바꾸는 글꼴 표나 글 없는 줄로도 메모리를 다 쓰지 못한다.
        let table = format!("begincmap 1 beginbfchar <41> <{}> endbfchar endcmap", "0041".repeat(20_000));
        let long = numbered(&[
            (1, b"<</Type/Catalog/Pages 2 0 R>>".to_vec()),
            (2, b"<</Type/Pages/Kids[3 0 R]>>".to_vec()),
            (3, b"<</Type/Page/Contents 4 0 R/Resources<</Font<</F1 5 0 R>>>>>>".to_vec()),
            (4, stream("", &format!("BT /F1 10 Tf ({}) Tj ET", "A".repeat(100_000))).into_bytes()),
            (5, b"<</Type/Font/Subtype/Type1/ToUnicode 6 0 R>>".to_vec()),
            (6, squeezed("", &table)),
        ]);
        assert!(extract(&[b"%PDF-1.7\n", &long[..]].concat(), 1000).unwrap().len() < 100_000);
    }

    // 여러 문서를 합친 PDF는 쪽마다 같은 글꼴과 글자표를 따로 담는다. 같은 표를 다시 읽느라 한도를 쓰지 않아 끝까지 읽는다.
    #[test]
    fn a_merged_file_is_read_to_the_end() {
        let table = format!("beginbfchar {}endbfchar", (0..4000).map(|n| format!("<{n:04X}> <{:04X}>\n", 0xac00 + n)).collect::<String>());
        let mut objects = vec![
            (1, b"<</Type/Catalog/Pages 2 0 R>>".to_vec()),
            (2, format!("<</Type/Pages/Kids[{}]>>", (0..100).map(|n| format!("{} 0 R ", 100 + n)).collect::<String>()).into_bytes()),
            (3, stream("", "BT /F1 10 Tf 72 700 Td <0000> Tj ET").into_bytes()),
        ];
        for n in 0..100 {
            objects.push((100 + n, format!("<</Type/Page/Contents 3 0 R/Resources<</Font<</F1 {} 0 R>>>>>>", 200 + n).into_bytes()));
            objects.push((200 + n, format!("<</Type/Font/Subtype/Type0/Encoding/Identity-H/ToUnicode {} 0 R>>", 300 + n).into_bytes()));
            objects.push((300 + n, squeezed("", &table)));
        }
        let file = [b"%PDF-1.7\n".to_vec(), numbered(&objects)].concat();
        assert_eq!(extract_within(&file, 10_000, 8 << 20).unwrap().matches('가').count(), 100);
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
