// 한글 문서(hwp 5.0) 읽기: 복합 파일 안의 구역 기록에서 글과 표를 뽑는다.
use crate::{
    document::{Table, Writer, PART, UNPACKED},
    ole::{u16_at, u32_at, utf16, Ole},
};
use std::io::Read;

// 구역 기록의 종류
const PARA_TEXT: u32 = 67;
const CTRL_HEADER: u32 = 71;
const LIST_HEADER: u32 = 72;
// 표를 뜻하는 조절 문자 이름("tbl "을 거꾸로 적는다)
const TABLE: &[u8] = b" lbt";

// 문단 글에서 조절 문자를 빼고 글자만 남긴다.
fn paragraph(data: &[u8]) -> String {
    let mut units = vec![];
    let mut at = 0;
    while at + 1 < data.len() {
        let unit = u16_at(data, at);
        at += 2;
        match unit {
            10 => units.push(b'\n' as u16),
            // 붙임표와 묶음·고정폭 빈칸
            24 => units.push(b'-' as u16),
            30 | 31 => units.push(b' ' as u16),
            0 | 13 | 25..=29 => {}
            // 나머지 조절 문자는 여덟 글자 자리를 차지한다. 탭만 글로 남긴다.
            1..=23 => {
                if unit == 9 {
                    units.push(b'\t' as u16);
                }
                at += 14;
            }
            _ => units.push(unit),
        }
    }
    String::from_utf16_lossy(&units)
}

// 읽는 중인 표와 지금 글을 넣을 칸
struct Open {
    level: u32,
    table: Table,
    cell: (usize, usize),
}

// 구역 하나의 기록을 차례로 읽어 글과 표로 옮긴다.
fn section(data: &[u8], out: &mut Writer) {
    let mut open: Vec<Open> = vec![];
    let mut at = 0;
    while at + 4 <= data.len() && !out.full {
        let header = u32_at(data, at);
        at += 4;
        let (tag, level) = (header & 0x3ff, header >> 10 & 0x3ff);
        let mut size = (header >> 20) as usize;
        if size == 0xfff {
            size = u32_at(data, at) as usize;
            at += 4;
        }
        let body = data.get(at..at.saturating_add(size)).unwrap_or(&[]);
        at = at.saturating_add(size);
        // 표보다 얕은 기록이 나오면 표가 끝난 것이다.
        while open.last().is_some_and(|table| level <= table.level) {
            close(&mut open, out);
        }
        match tag {
            CTRL_HEADER if body.starts_with(TABLE) => open.push(Open { level, table: Table::default(), cell: (0, 0) }),
            // 칸의 시작: 문단 목록 정보 8바이트 뒤에 칸·줄 번호가 있다.
            LIST_HEADER => {
                if let Some(table) = open.last_mut().filter(|table| level == table.level + 1 && body.len() >= 24) {
                    table.cell = (u16_at(body, 10) as usize, u16_at(body, 8) as usize);
                }
            }
            PARA_TEXT => {
                let text = paragraph(body) + "\n";
                match open.last_mut() {
                    Some(table) => table.table.cells.entry(table.cell).or_default().push_str(&text),
                    None => out.text(&text),
                }
            }
            _ => {}
        }
    }
    while !open.is_empty() {
        close(&mut open, out);
    }
}

// 끝난 표를 내보낸다. 표 안의 표는 바깥 칸의 글로 합친다.
fn close(open: &mut Vec<Open>, out: &mut Writer) {
    let Some(done) = open.pop() else { return };
    match open.last_mut() {
        Some(outer) => {
            let cell = outer.table.cells.entry(outer.cell).or_default();
            for text in done.table.cells.into_values().filter(|text| !text.trim().is_empty()) {
                cell.push_str(text.trim());
                cell.push('\n');
            }
        }
        None => out.table(done.table),
    }
}

// 한글 문서의 글과 표를 읽는다. 암호가 걸려 있으면 None, 일부만 읽었으면 그 이유를 돌려준다.
pub fn read(ole: &Ole, out: &mut Writer) -> Option<Option<String>> {
    let header = ole.stream("FileHeader", 256)?;
    let flags = u32_at(&header, 36);
    if flags & 0b10 != 0 {
        return None;
    }
    // 배포용·보안 문서의 본문은 잠겨 있다. 잠그지 않고 넣어 둔 첫 장 글만 보여 준다.
    if flags & 0b1_0100 != 0 {
        out.text(&utf16(&ole.stream("PrvText", 64 * 1024).unwrap_or_default()));
        return Some(Some("배포용으로 잠근 한글 문서라 첫 장의 글만 보여 줍니다. 전체는 한글에서 열어 확인해 주세요.".into()));
    }
    let mut left = UNPACKED;
    for index in 0.. {
        let Some(stored) = ole.stream(&format!("BodyText/Section{index}"), PART as usize) else { break };
        left = left.saturating_sub(stored.len() as u64);
        let mut data = vec![];
        if flags & 1 != 0 {
            // 중간에 깨진 구역도 그 앞까지는 보여 준다.
            let _ = flate2::read::DeflateDecoder::new(&stored[..]).take(PART.min(left)).read_to_end(&mut data);
            left = left.saturating_sub(data.len() as u64);
        } else {
            data = stored;
        }
        section(&data, out);
        if out.full || left == 0 {
            break;
        }
    }
    Some(None)
}
