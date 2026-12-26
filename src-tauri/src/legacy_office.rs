// 구형 오피스(97~2003) 문서 읽기: doc·xls·ppt에서 글을 뽑는다.
use crate::{
    document::{number_format, show_number, Table, Writer, PART},
    ole::{u16_at, u32_at, utf16, Ole},
};
use std::collections::{BTreeMap, HashMap};

// 한 글자를 1바이트로 줄여 적은 글(서유럽 글자표)을 바꾼다.
fn narrow(bytes: &[u8]) -> String {
    // 0x80~0x9f 자리에는 따옴표·줄표 같은 기호가 있다.
    const MARKS: [char; 32] = [
        '€', ' ', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', ' ', 'Ž', ' ', ' ', '‘', '’', '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', ' ', 'ž', 'Ÿ',
    ];
    bytes.iter().map(|byte| if (0x80..0xa0).contains(byte) { MARKS[*byte as usize - 0x80] } else { *byte as char }).collect()
}

// 워드 97~2003: 글 조각 표(CLX)를 따라 본문을 이어 붙인다. 암호가 걸려 있으면 None이다.
pub fn word(ole: &Ole, out: &mut Writer) -> Option<()> {
    let document = ole.stream("WordDocument", PART as usize * 4)?;
    let flags = u16_at(&document, 0x0a);
    if flags & 0x0100 != 0 {
        return None;
    }
    let table = ole.stream(if flags & 0x0200 != 0 { "1Table" } else { "0Table" }, PART as usize)?;
    let start = u32_at(&document, 0x01a2) as usize;
    let clx = table.get(start..start.saturating_add(u32_at(&document, 0x01a6) as usize).min(table.len())).unwrap_or(&[]);
    // 앞에 놓인 서식 묶음(1)을 건너뛰고 조각 표(2)를 찾는다.
    let mut at = 0;
    while clx.get(at) == Some(&1) {
        at += 3 + u16_at(clx, at + 1) as usize;
    }
    let mut text = String::new();
    if clx.get(at) == Some(&2) {
        let pieces = &clx[(at + 5).min(clx.len())..];
        let count = pieces.len().saturating_sub(4) / 12;
        for index in 0..count {
            let length = u32_at(pieces, index * 4 + 4).saturating_sub(u32_at(pieces, index * 4)) as usize;
            let place = u32_at(pieces, (count + 1) * 4 + index * 8 + 2);
            let from = (place & 0x3fff_ffff) as usize;
            // 이 표시가 있으면 한 글자가 1바이트다.
            if place & 0x4000_0000 != 0 {
                text.push_str(&narrow(document.get(from / 2..(from / 2).saturating_add(length)).unwrap_or(&[])));
            } else {
                text.push_str(&utf16(document.get(from..from.saturating_add(length * 2)).unwrap_or(&[])));
            }
            if text.len() > 4 * 1024 * 1024 {
                break;
            }
        }
    }
    // 필드는 명령(0x13~0x14)을 버리고 결과(0x14~0x15)만 남긴다. 표의 칸 끝(0x07)은 탭으로 바꾼다.
    let mut hidden: Vec<bool> = vec![];
    let mut clean = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            // 필드 안의 필드는 스무 겹까지다.
            '\u{13}' if hidden.len() < 64 => hidden.push(true),
            '\u{14}' => {
                if let Some(last) = hidden.last_mut() {
                    *last = false;
                }
            }
            '\u{15}' => {
                hidden.pop();
            }
            _ if hidden.contains(&true) => {}
            '\r' | '\u{0b}' | '\u{0c}' | '\u{0e}' => clean.push('\n'),
            // 줄의 마지막 칸 뒤에는 칸 끝 표시가 한 번 더 온다.
            '\u{07}' if clean.ends_with('\t') => {
                clean.pop();
                clean.push('\n');
            }
            '\u{07}' => clean.push('\t'),
            '\u{1e}' => clean.push('-'),
            '\t' => clean.push('\t'),
            _ if c.is_control() => {}
            _ => clean.push(c),
        }
    }
    out.text(&clean);
    Some(())
}

// 구형 엑셀의 글자 값 하나를 읽는다. 돌려주는 값은 (글자, 다음 위치)다.
// 긴 글자는 이어지는 기록(CONTINUE)으로 나뉘고, 그때마다 글자 폭 표시가 다시 나온다.
fn long_text(parts: &[&[u8]], part: &mut usize, at: &mut usize) -> Option<String> {
    // 기록 경계를 넘어 한 바이트씩 읽는다.
    let byte = |part: &mut usize, at: &mut usize| -> Option<u8> {
        while *at >= parts.get(*part)?.len() {
            *part += 1;
            *at = 0;
        }
        *at += 1;
        Some(parts[*part][*at - 1])
    };
    let length = byte(part, at)? as usize | (byte(part, at)? as usize) << 8;
    let flags = byte(part, at)?;
    let mut extra = 0;
    if flags & 8 != 0 {
        extra += 4 * (byte(part, at)? as usize | (byte(part, at)? as usize) << 8);
    }
    if flags & 4 != 0 {
        extra += (0..4).try_fold(0usize, |sum, n| Some(sum | (byte(part, at)? as usize) << (8 * n)))?;
    }
    let mut wide = flags & 1 != 0;
    let mut units = Vec::with_capacity(length.min(4096));
    for _ in 0..length {
        if *at >= parts.get(*part)?.len() {
            *part += 1;
            *at = 1;
            wide = parts.get(*part)?.first()? & 1 != 0;
        }
        let low = byte(part, at)? as u16;
        units.push(if wide { low | (byte(part, at)? as u16) << 8 } else { low });
    }
    for _ in 0..extra {
        byte(part, at)?;
    }
    Some(String::from_utf16_lossy(&units))
}

// 짧은 글자 값(길이 1~2바이트)을 읽는다. 엑셀 95 이전 파일은 옛 글자표를 쓴다.
fn short_text(data: &[u8], wide_length: bool, modern: bool) -> String {
    let start = if wide_length { 2 } else { 1 };
    let length = if wide_length { u16_at(data, 0) as usize } else { data.first().copied().unwrap_or(0) as usize };
    if !modern {
        return crate::content::decode(data.get(start..(start + length).min(data.len())).unwrap_or(&[]));
    }
    let wide = data.get(start).is_some_and(|flags| flags & 1 != 0);
    let end = (start + 1 + length * if wide { 2 } else { 1 }).min(data.len());
    let bytes = data.get(start + 1..end).unwrap_or(&[]);
    if wide { utf16(bytes) } else { bytes.iter().map(|byte| *byte as char).collect() }
}

// 압축해 적은 숫자(RK)를 푼다.
fn packed(value: u32) -> f64 {
    let number = if value & 2 != 0 { (value as i32 >> 2) as f64 } else { f64::from_bits(((value & 0xffff_fffc) as u64) << 32) };
    if value & 1 != 0 { number / 100.0 } else { number }
}

// 엑셀 97~2003: 시트마다 칸 값을 모아 표로 만든다. 암호가 걸려 있으면 None이다.
pub fn excel(ole: &Ole, out: &mut Writer) -> Option<()> {
    let data = ole.stream("Workbook", PART as usize * 2).or_else(|| ole.stream("Book", PART as usize * 2))?;
    let (mut names, mut shared, mut formats, mut styles): (Vec<String>, Vec<String>, HashMap<u16, String>, Vec<u16>) = Default::default();
    // 시트가 시작하는 자리 → 시트 순번
    let mut starts: HashMap<usize, usize> = HashMap::new();
    let (mut modern, mut from_1904) = (true, false);
    let mut tables: BTreeMap<usize, Table> = BTreeMap::new();
    let (mut sheet, mut waiting) = (usize::MAX, None);
    // 모은 칸 글자의 크기. 긴 글 하나를 수많은 칸이 함께 쓸 수 있어 한도를 둔다.
    let mut filled = 0;
    let mut at = 0;
    while at + 4 <= data.len() && filled < PART as usize {
        let place = at;
        let (kind, size) = (u16_at(&data, at), u16_at(&data, at + 2) as usize);
        let body = data.get(at + 4..(at + 4 + size).min(data.len())).unwrap_or(&[]);
        at += 4 + size;
        let show = |value: f64| {
            let format = styles.get(u16_at(body, 4) as usize).copied().unwrap_or(0);
            show_number(value, number_format(format as usize, formats.get(&format).map(String::as_str)), from_1904)
        };
        let cell = (u16_at(body, 0) as usize, u16_at(body, 2) as usize);
        let mut put = |cell: (usize, usize), text: String| {
            if sheet != usize::MAX && !text.trim().is_empty() {
                filled += text.len();
                tables.entry(sheet).or_default().cells.insert(cell, text);
            }
        };
        match kind {
            0x2f => return None,
            // 시트의 시작
            0x0809 | 0x0409 | 0x0209 => {
                modern = kind == 0x0809 && u16_at(body, 0) >= 0x0600;
                sheet = starts.get(&place).copied().unwrap_or(usize::MAX);
            }
            0x85 => {
                let mut name = short_text(body.get(6..).unwrap_or(&[]), false, modern);
                if body.get(4).is_some_and(|state| state & 3 != 0) {
                    name.push_str(" (숨긴 시트)");
                }
                starts.entry(u32_at(body, 0) as usize).or_insert(names.len());
                names.push(name);
            }
            0x22 => from_1904 = u16_at(body, 0) == 1,
            0x041e | 0x1e => {
                // 엑셀의 표시 형식은 255자까지다.
                formats.insert(u16_at(body, 0), short_text(body.get(2..).unwrap_or(&[]), modern, modern).chars().take(255).collect());
            }
            0xe0 => styles.push(u16_at(body, 2)),
            // 공유 글자: 이어지는 기록까지 한꺼번에 읽는다.
            0xfc => {
                let mut parts = vec![body];
                while u16_at(&data, at) == 0x3c && at + 4 <= data.len() {
                    let size = u16_at(&data, at + 2) as usize;
                    parts.push(data.get(at + 4..(at + 4 + size).min(data.len())).unwrap_or(&[]));
                    at += 4 + size;
                }
                let (mut part, mut offset) = (0, 8);
                while let Some(text) = (shared.len() < 1_000_000).then(|| long_text(&parts, &mut part, &mut offset)).flatten() {
                    shared.push(text);
                }
            }
            0xfd => put(cell, shared.get(u32_at(body, 6) as usize).cloned().unwrap_or_default()),
            0x0204 => put(cell, short_text(body.get(6..).unwrap_or(&[]), true, modern)),
            0x0203 => put(cell, show(f64::from_bits(u32_at(body, 6) as u64 | (u32_at(body, 10) as u64) << 32))),
            0x027e => put(cell, show(packed(u32_at(body, 6)))),
            0xbd => {
                for (index, item) in body.get(4..body.len().saturating_sub(2)).unwrap_or(&[]).chunks_exact(6).enumerate() {
                    let format = styles.get(u16_at(item, 0) as usize).copied().unwrap_or(0);
                    let format = number_format(format as usize, formats.get(&format).map(String::as_str));
                    put((cell.0, cell.1 + index), show_number(packed(u32_at(item, 2)), format, from_1904));
                }
            }
            // 수식은 저장해 둔 결과를 보여 준다. 결과가 글자면 바로 뒤 기록에 있다.
            0x06 | 0x0406 | 0x0206 => {
                if u16_at(body, 12) != 0xffff {
                    put(cell, show(f64::from_bits(u32_at(body, 6) as u64 | (u32_at(body, 10) as u64) << 32)));
                } else {
                    match body.get(6) {
                        Some(0) => waiting = Some(cell),
                        Some(1) => put(cell, if body.get(8) == Some(&1) { "TRUE" } else { "FALSE" }.into()),
                        _ => {}
                    }
                }
            }
            0x0207 => {
                if let Some(cell) = waiting.take() {
                    put(cell, short_text(body, true, modern));
                }
            }
            _ => {}
        }
    }
    let mut cut = false;
    for (sheet, table) in tables {
        out.title(&names[sheet]);
        out.table(table);
        // 긴 시트는 앞부분만 보여 주고, 다음 시트는 이어서 읽는다.
        cut |= out.full;
        out.full = out.left == 0;
        if out.full {
            break;
        }
    }
    out.full |= cut;
    Some(())
}

// 파워포인트 기록 하나를 읽는다: (내부 번호, 종류, 내용)
fn record(data: &[u8], at: usize) -> Option<(u16, u16, &[u8])> {
    let size = u32_at(data, at + 4) as usize;
    (at + 8 <= data.len()).then(|| (u16_at(data, at), u16_at(data, at + 2), data.get(at + 8..at.saturating_add(8).saturating_add(size).min(data.len())).unwrap_or(&[])))
}

// 묶음 기록 안을 차례로 훑어 글자 기록을 모은다.
fn texts(data: &[u8], depth: usize, out: &mut Writer) {
    let mut at = 0;
    while let Some((head, kind, body)) = record(data, at) {
        out.step();
        match kind {
            // 글자 기록: 2바이트 글자(4000)와 1바이트 글자(4008)
            4000 => {
                out.text(&utf16(body).replace(['\r', '\u{0b}'], "\n"));
                out.text("\n");
            }
            4008 => {
                out.text(&narrow(body).replace(['\r', '\u{0b}'], "\n"));
                out.text("\n");
            }
            // 서식 원본(마스터)의 안내 글은 뺀다.
            1016 => {}
            4080 if head >> 4 == 1 => {}
            _ if head & 0xf == 0xf && depth < 16 => texts(body, depth + 1, out),
            _ => {}
        }
        at += 8 + body.len();
        if out.full {
            return;
        }
    }
}

// 파워포인트 97~2003: 지금 쓰는 슬라이드만 골라 글을 읽는다. 고치기 전 내용도 파일에 남아 있기 때문이다.
pub fn slides(ole: &Ole, out: &mut Writer) -> Option<()> {
    let data = ole.stream("PowerPoint Document", PART as usize * 4)?;
    let user = ole.stream("Current User", 4096).unwrap_or_default();
    if u32_at(&user, 12) == 0xf3d1_c4df {
        return None;
    }
    // 마지막 저장 기록부터 거슬러 올라가며 번호별 최신 위치를 모은다.
    let mut places: BTreeMap<u32, usize> = BTreeMap::new();
    let mut edit = u32_at(&user, 16) as usize;
    for _ in 0..1000 {
        let Some((_, 4085, body)) = record(&data, edit) else { break };
        if let Some((_, 6002, list)) = record(&data, u32_at(body, 12) as usize) {
            let mut at = 0;
            while at + 4 <= list.len() && !out.full {
                let head = u32_at(list, at);
                at += 4;
                for index in 0..head >> 20 {
                    out.step();
                    places.entry((head & 0xf_ffff) + index).or_insert(u32_at(list, at) as usize);
                    at += 4;
                }
            }
        }
        match u32_at(body, 8) as usize {
            0 => break,
            before => edit = before,
        }
    }
    if places.is_empty() {
        texts(&data, 0, out);
        return Some(());
    }
    // 문서 전체 기록(1000)의 개요 글을 먼저, 이어서 슬라이드(1006)의 글 상자를 읽는다.
    for wanted in [1000, 1006] {
        for place in places.values() {
            if let Some((_, _, body)) = record(&data, *place).filter(|(_, kind, _)| *kind == wanted) {
                texts(body, 0, out);
            }
        }
    }
    Some(())
}

// 서식 있는 글(RTF)에서 글자만 뽑는다. 한글은 완성형 바이트(\'b0\'a1)나 유니코드 번호(\u44032)로 적혀 있다.
pub fn rich_text(data: &[u8]) -> String {
    // 글이 아닌 묶음: 글꼴·색·스타일 목록, 그림, 문서 정보
    const HIDDEN: [&str; 12] = ["fonttbl", "colortbl", "stylesheet", "pict", "info", "object", "themedata", "datastore", "listtable", "listoverridetable", "rsidtbl", "generator"];
    let mut out = String::new();
    let mut bytes: Vec<u8> = vec![];
    // 묶음마다 (글이 아닌지, 유니코드 뒤에 건너뛸 대체 글자 수)
    let mut groups = vec![(false, 1usize)];
    let (mut at, mut skip) = (0, 0usize);
    while at < data.len() {
        let hidden = groups.last().is_some_and(|group| group.0);
        let c = data[at];
        at += 1;
        // 완성형은 두 바이트가 한 글자라 이어진 바이트를 모아 한 번에 바꾼다.
        if !(c == b'\\' && data.get(at) == Some(&b'\'')) && !bytes.is_empty() {
            out.push_str(&crate::content::decode(&std::mem::take(&mut bytes)));
        }
        match c {
            b'{' if groups.len() < 100_000 => groups.push(*groups.last().unwrap_or(&(false, 1))),
            b'}' => {
                if groups.len() > 1 {
                    groups.pop();
                }
            }
            b'\r' | b'\n' => {}
            b'\\' => {
                let start = at;
                while data.get(at).is_some_and(u8::is_ascii_alphabetic) {
                    at += 1;
                }
                let word = std::str::from_utf8(&data[start..at]).unwrap_or("");
                if word.is_empty() {
                    let symbol = data.get(at).copied().unwrap_or(b' ');
                    at += 1;
                    match symbol {
                        b'\'' => {
                            let byte = data.get(at..at + 2).and_then(|hex| u8::from_str_radix(std::str::from_utf8(hex).ok()?, 16).ok());
                            at += 2;
                            if skip > 0 {
                                skip -= 1;
                            } else if let Some(byte) = byte.filter(|_| !hidden) {
                                bytes.push(byte);
                            }
                        }
                        b'*' => groups.last_mut().unwrap_or(&mut (false, 1)).0 = true,
                        b'\\' | b'{' | b'}' if !hidden => out.push(symbol as char),
                        b'~' if !hidden => out.push(' '),
                        b'_' if !hidden => out.push('-'),
                        // 맥에서 저장한 글은 문단 끝을 역슬래시와 줄바꿈으로 적는다.
                        b'\r' | b'\n' if !hidden => out.push('\n'),
                        _ => {}
                    }
                    continue;
                }
                let digits = at;
                while data.get(at).is_some_and(|c| c.is_ascii_digit() || *c == b'-' && at == digits) {
                    at += 1;
                }
                let value: Option<i32> = std::str::from_utf8(&data[digits..at]).ok().and_then(|text| text.parse().ok());
                at += (data.get(at) == Some(&b' ')) as usize;
                match word {
                    _ if HIDDEN.contains(&word) => groups.last_mut().unwrap_or(&mut (false, 1)).0 = true,
                    "uc" => groups.last_mut().unwrap_or(&mut (false, 1)).1 = value.unwrap_or(1).clamp(0, 8) as usize,
                    "u" if !hidden => {
                        out.push(char::from_u32(value.unwrap_or(0) as u16 as u32).unwrap_or(' '));
                        skip = groups.last().map_or(1, |group| group.1);
                    }
                    "par" | "line" | "row" | "sect" | "page" if !hidden => out.push('\n'),
                    "tab" | "cell" if !hidden => out.push('\t'),
                    _ => {}
                }
            }
            _ if hidden => {}
            _ if skip > 0 => skip -= 1,
            _ => out.push(c as char),
        }
    }
    out
}
