// 복합 파일(OLE) 읽기: 한글 문서(hwp)와 구형 오피스(doc·xls·ppt)는 파일 하나 안에 작은 파일 시스템을 둔다.
// 필요한 스트림만 읽어서 그림이 많은 큰 문서도 빨리 연다.
use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    fs::File,
    io::{Read, Seek, SeekFrom},
    path::Path,
};

pub const SIGNATURE: [u8; 8] = [0xd0, 0xcf, 0x11, 0xe0, 0xa1, 0xb1, 0x1a, 0xe1];
// 이 값부터는 섹터 번호가 아니라 사슬의 끝·빈 섹터 표시다.
const END: u32 = 0xffff_fffa;
// 이보다 작은 스트림은 64바이트 조각을 모아 둔 작은 저장소에 들어 있다.
const SMALL: u64 = 4096;

// 스트림 하나의 첫 섹터와 크기
#[derive(Clone, Copy)]
struct Stream {
    start: u32,
    size: u64,
}

// 연 복합 파일
pub struct Ole {
    file: RefCell<File>,
    sector: usize,
    // 파일에 든 섹터 수. 사슬은 이보다 길 수 없다.
    sectors: usize,
    fat: Vec<u32>,
    small_fat: Vec<u32>,
    small: Vec<u8>,
    streams: HashMap<String, Stream>,
}

// 리틀 엔디언 정수를 읽는다. 범위를 벗어나면 0이다.
pub fn u16_at(data: &[u8], at: usize) -> u16 {
    data.get(at..at + 2).map_or(0, |b| u16::from_le_bytes([b[0], b[1]]))
}
pub fn u32_at(data: &[u8], at: usize) -> u32 {
    data.get(at..at + 4).map_or(0, |b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

// UTF-16(리틀 엔디언) 바이트를 글자로 바꾼다.
pub fn utf16(bytes: &[u8]) -> String {
    let units: Vec<u16> = bytes.chunks_exact(2).map(|b| u16::from_le_bytes([b[0], b[1]])).collect();
    String::from_utf16_lossy(&units)
}

impl Ole {
    // 복합 파일을 열고 목록을 읽는다. 복합 파일이 아니거나 망가졌으면 None이다.
    pub fn open(path: &Path) -> Option<Self> {
        let mut file = File::open(path).ok()?;
        let mut header = [0u8; 512];
        file.read_exact(&mut header).ok()?;
        if !header.starts_with(&SIGNATURE) {
            return None;
        }
        let sector = match u16_at(&header, 0x1e) {
            9 => 512,
            12 => 4096,
            _ => return None,
        };
        let sectors = file.metadata().ok()?.len() as usize / sector + 1;
        let mut ole = Self { file: RefCell::new(file), sector, sectors, fat: vec![], small_fat: vec![], small: vec![], streams: HashMap::new() };

        // 섹터 사슬 표(FAT)가 놓인 섹터 목록: 머리말에 109개, 넘치면 따로 이어진다.
        let mut tables: Vec<u32> = (0..109).map(|n| u32_at(&header, 0x4c + n * 4)).take_while(|n| *n < END).collect();
        let mut next = u32_at(&header, 0x44);
        // 망가진 파일에서는 같은 섹터로 되돌아올 수 있어 섹터 수만큼만 따라간다.
        for _ in 0..sectors {
            if next >= END {
                break;
            }
            let block = ole.read(next, 1)?;
            tables.extend((0..sector / 4 - 1).map(|n| u32_at(&block, n * 4)).take_while(|n| *n < END));
            next = u32_at(&block, sector - 4);
        }
        for table in tables.into_iter().take(sectors) {
            let block = ole.read(table, 1)?;
            ole.fat.extend(block.chunks_exact(4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]])));
        }
        ole.small_fat = ole.chain(u32_at(&header, 0x3c), usize::MAX).chunks_exact(4).map(|b| u32_at(b, 0)).collect();
        let directory = ole.chain(u32_at(&header, 0x30), 64 * 1024 * 1024);
        let root = Stream { start: u32_at(&directory, 0x74), size: u32_at(&directory, 0x78) as u64 };
        ole.small = ole.chain(root.start, root.size as usize);
        ole.streams = streams(&directory);
        Some(ole)
    }

    // 이어진 섹터 여러 개를 한 번에 읽는다. 파일 끝을 넘으면 있는 만큼만 돌려준다.
    fn read(&self, first: u32, count: usize) -> Option<Vec<u8>> {
        let mut file = self.file.borrow_mut();
        file.seek(SeekFrom::Start((first as u64 + 1) * self.sector as u64)).ok()?;
        let mut data = vec![];
        (&mut *file).take((count * self.sector) as u64).read_to_end(&mut data).ok()?;
        data.resize(count * self.sector, 0);
        Some(data)
    }

    // 사슬을 따라가며 limit 바이트까지 읽는다.
    fn chain(&self, start: u32, limit: usize) -> Vec<u8> {
        let mut out = vec![];
        let mut at = start;
        let mut seen = 0;
        while at < END && out.len() < limit && seen <= self.sectors {
            let first = at;
            let mut count = 1;
            while self.fat.get(at as usize) == Some(&(at + 1)) && out.len() + count * self.sector < limit {
                at += 1;
                count += 1;
            }
            let Some(data) = self.read(first, count) else { break };
            out.extend(data);
            seen += count;
            at = self.fat.get(at as usize).copied().unwrap_or(END);
        }
        out.truncate(limit);
        out
    }

    // 스트림이 있는지 확인한다.
    pub fn has(&self, name: &str) -> bool {
        self.streams.contains_key(name)
    }

    // 스트림 내용을 limit 바이트까지 읽는다. 폴더 안의 스트림은 "BodyText/Section0"처럼 쓴다.
    pub fn stream(&self, name: &str, limit: usize) -> Option<Vec<u8>> {
        let stream = *self.streams.get(name)?;
        let limit = limit.min(stream.size as usize);
        if stream.size >= SMALL {
            return Some(self.chain(stream.start, limit));
        }
        let mut out = vec![];
        let mut at = stream.start as usize;
        while out.len() < limit {
            let Some(piece) = self.small.get(at * 64..(at + 1) * 64) else { break };
            out.extend_from_slice(piece);
            at = *self.small_fat.get(at).unwrap_or(&END) as usize;
        }
        out.truncate(limit);
        Some(out)
    }
}

// 목록 섹터에서 스트림 이름(폴더 포함)과 위치를 모은다. 목록은 폴더마다 이진 트리로 이어진다.
fn streams(directory: &[u8]) -> HashMap<String, Stream> {
    let mut found = HashMap::new();
    let mut seen = HashSet::new();
    let mut waiting = vec![(u32_at(directory, 0x4c), String::new())];
    while let Some((index, folder)) = waiting.pop() {
        let Some(entry) = directory.get(index as usize * 128..(index as usize + 1) * 128) else { continue };
        if !seen.insert(index) {
            continue;
        }
        let length = (u16_at(entry, 0x40) as usize).clamp(2, 64) - 2;
        let name = format!("{folder}{}", utf16(&entry[..length]));
        waiting.push((u32_at(entry, 0x44), folder.clone()));
        waiting.push((u32_at(entry, 0x48), folder));
        match entry[0x42] {
            // 이름을 이어 붙이므로 끝없이 겹친 폴더는 따라가지 않는다.
            1 if name.len() < 1000 => waiting.push((u32_at(entry, 0x4c), format!("{name}/"))),
            2 => {
                found.insert(name, Stream { start: u32_at(entry, 0x74), size: u32_at(entry, 0x78) as u64 });
            }
            _ => {}
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    // 섹터 번호가 서로를 가리키게 망가진 파일도 끝까지 읽고 멈춘다.
    #[test]
    fn looped_sectors_never_stop_reading() {
        let mut header = [0u8; 512];
        header[..8].copy_from_slice(&SIGNATURE);
        header[0x1e] = 9;
        let set = |bytes: &mut [u8], at: usize, value: u32| bytes[at..at + 4].copy_from_slice(&value.to_le_bytes());
        // 머리말에 적힌 표 목록은 첫 섹터 하나이고, 이어지는 표 목록·폴더 목록·작은 저장소는 모두 둘째 섹터에서 시작한다.
        (0..109).for_each(|n| set(&mut header, 0x4c + n * 4, if n == 0 { 0 } else { u32::MAX }));
        [0x30, 0x3c, 0x44].iter().for_each(|at| set(&mut header, *at, 1));
        // 첫 섹터(표)는 둘째와 셋째 섹터가 서로를 가리키고, 둘째 섹터는 더할 표 없이 자기 자신을 다음으로 가리킨다.
        let (mut table, mut list) = ([0xffu8; 512], [0xffu8; 512]);
        set(&mut table, 4, 2);
        set(&mut table, 8, 1);
        set(&mut list, 508, 1);
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("고리.xls");
        std::fs::write(&path, [&header[..], &table, &list, &list].concat()).unwrap();
        let ole = Ole::open(&path).unwrap();
        assert!(!ole.has("Workbook") && ole.chain(1, usize::MAX).len() <= 6 * 512);
    }
}
