// 같은 문서의 버전 모으기와 다음 버전 이름. 이름에서 버전·날짜·사본 표시를 떼어 낸 ‘문서 이름’이 같으면 같은 문서로 본다.
use crate::{
    model::{Entry, Location},
    search::normalize,
    store::Engine,
    table::{extension, letters, TEMPORARY},
};
use chrono::{Datelike, NaiveDate};
use regex::Regex;
use serde_json::{json, Value};
use std::{path::Path, sync::LazyLock};

// 한 번에 보여 주는 버전 수
const LIMIT: usize = 200;
// 형식이 달라도 같은 문서로 보는 확장자 묶음. PDF는 어느 묶음이든 함께 보여 준다.
const FAMILIES: [&str; 4] = ["hwp hwpx hwt doc docx docm odt rtf", "xls xlsx xlsm xlsb csv ods cell", "ppt pptx pptm pps ppsx odp show", "dwg dxf dgn"];
// 이름 앞뒤에서 떼어 내는 날짜: 2026-03-01 · 20260301 · 260301 · 26.3.1 · 2026년 3월 1일
const DATE: &str = r"(?:(?:19|20)\d{2}[-_. ]?(?:0[1-9]|1[0-2])[-_. ]?(?:0[1-9]|[12]\d|3[01])|[123]\d(?:0[1-9]|1[0-2])(?:0[1-9]|[12]\d|3[01])|(?:20)?\d{2}[-.]\d{1,2}[-.]\d{1,2}|(?:(?:20)?\d{2}년\s*)?\d{1,2}월\s*\d{1,2}일)";
// 버전·상태 표시. 구분자 없이 한글 바로 뒤에 붙어 있어도 표시로 본다.
const MARK: &str = r"(?:v|ver|version|rev)[. ]?\d+(?:\.\d+)*[a-z]?|[(\[]\d{1,3}[)\]]|(?:사본|복사본|copy)[\s(]*\d*|(?:최*종|최최종)\s*(?:수정)?(?:본|안|판)?\d*|수정\s*(?:본|안|최종본?)\d*|(?:개정|검토|보완|확정|초|교정)(?:본|안|판)\d*|(?:제?\d{1,2}차)\s*(?:수정|검토|보완|개정|초|제출)*(?:본|안)?|final|draft";
// 구분자가 앞에 있을 때만 표시로 보는 말. ‘계약 변경’처럼 문서 이름의 일부일 수 있는 말은 밑줄·괄호 뒤에서만 뗀다.
const LOOSE: &str = r"r\d{1,3}|수정|최신|백업|backup|bak|old|new|구버전|신버전";
const STRICT: &str = r"검토|보완|개정|변경|확정|완료|완성|제출|배포|회신|승인|결재|서명|날인|작성|수정중|작성중|검토중|제출용|배포용|인쇄용|원본";

// 이름 끝의 표시 하나. 1: 구분자, 2: 한글 뒤에 붙어도 되는 표시, 3: 구분자가 있어야 하는 표시, 4: 밑줄·괄호 뒤에서만 인정하는 표시
static TAIL: LazyLock<Regex> = LazyLock::new(|| Regex::new(&format!(r"([\s_\-.,+~·(\[]*)(?:({DATE}(?:[-_ ]\d{{4}}(?:\d{{2}})?)?|{MARK})|({LOOSE})|({STRICT}))[\s)\]]*$")).unwrap());
// ‘보고서_0315’처럼 한글 이름 뒤의 월일 네 자리
static MONTH_DAY: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[가-힣]([\s_(]+)((?:0[1-9]|1[0-2])(?:0[1-9]|[12]\d|3[01]))[\s)]*$").unwrap());
// 이름 앞의 날짜와 ‘[최종]’ 같은 표시
static HEAD: LazyLock<Regex> = LazyLock::new(|| Regex::new(&format!(r"^(?:{DATE}[\s_\-.]+|[(\[](?:{DATE}|{MARK}|{LOOSE}|{STRICT})[)\]][\s_\-.]*|(?:최종|수정|초안|사본|복사본)[_\-]+)")).unwrap());

// 확장자를 뺀 이름에서 버전·날짜·사본 표시를 떼어 낸 문서 이름을 구한다.
fn title(stem: &str) -> String {
    let mut rest = stem;
    loop {
        let next = if let Some(found) = MONTH_DAY.captures(rest) {
            &rest[..found.get(1).unwrap().start()]
        } else if let Some(found) = TAIL.captures(rest) {
            let separator = &found[1];
            let before = &rest[..found.get(0).unwrap().start()];
            // dev2·ABC1처럼 영문·숫자에 바로 붙은 글자는 이름의 일부다.
            let attached = separator.is_empty() && (found.get(2).is_none() || before.chars().last().is_none_or(|c| c.is_ascii_alphanumeric()));
            if attached || (found.get(4).is_some() && !separator.contains(['_', '-', '(', '['])) {
                break;
            }
            before
        } else {
            break;
        };
        if key(next).chars().count() < 2 {
            break;
        }
        rest = next;
    }
    while let Some(found) = HEAD.find(rest) {
        if key(&rest[found.end()..]).chars().count() < 2 {
            break;
        }
        rest = &rest[found.end()..];
    }
    rest.trim_matches(|c: char| c.is_whitespace() || "_-.,+~·".contains(c)).to_owned()
}

// 띄어쓰기·구분자 차이를 없앤 비교용 이름
fn key(title: &str) -> String {
    title.chars().filter(|c| c.is_alphanumeric()).collect()
}

// 확장자를 뺀 소문자 이름
fn stem(name: &str, directory: bool) -> &str {
    match extension(name) {
        "" => name,
        _ if directory => name,
        extension => &name[..name.len() - extension.len() - 1],
    }
}

// 두 확장자가 같은 문서의 다른 형식일 수 있는지 본다.
fn related(first: &str, second: &str) -> bool {
    let family = |extension: &str| FAMILIES.iter().position(|items| items.split(' ').any(|item| item == extension));
    first == second
        || match (family(first), family(second)) {
            (Some(first), Some(second)) => first == second,
            (Some(_), None) => second == "pdf",
            (None, Some(_)) => first == "pdf",
            _ => false,
        }
}

// 고른 파일과 같은 문서의 버전을 연결 폴더 전체와 지금 폴더에서 찾아 최신순으로 돌려준다.
pub fn list(engine: &Engine, location: &Location) -> Result<Value, String> {
    let chosen = crate::quick_access::entry(engine, location)?;
    let directory = chosen.kind == "directory";
    let title = title(&normalize(stem(&chosen.name, directory)));
    let key = key(&title);
    let bits = letters(&key);
    // 표시를 떼기 전에도 문서 이름의 글자는 차례대로 들어 있으므로, 그런 이름만 자세히 비교한다.
    let same = |name: &str, folder: bool, extension: &str| {
        folder == directory && (directory || related(&chosen.extension, extension)) && {
            let stem = stem(name, folder);
            self::key(stem).contains(&key) && self::key(&self::title(stem)) == key
        }
    };
    let mut found: Vec<Entry> = vec![];
    {
        let store = engine.store.lock().unwrap();
        for table in &store.index.tables {
            for record in &table.records {
                if record.flags & TEMPORARY == 0 && bits & !record.letters == 0 && same(record.lower(), record.directory(), record.extension()) {
                    found.push(table.entry(record));
                }
            }
        }
    }
    // 방금 만들었거나 색인하지 않은 폴더의 파일도 빠지지 않게 지금 폴더는 디스크에서 읽는다.
    let folder = Location { root_id: chosen.root_id.clone(), path: chosen.parent.clone() };
    for entry in engine.list(&folder).unwrap_or_default() {
        if !crate::visibility::temporary(&entry.name) && same(&normalize(&entry.name), entry.kind == "directory", &entry.extension) {
            found.retain(|old| old.id != entry.id);
            found.push(entry);
        }
    }
    if found.iter().all(|entry| entry.id != chosen.id) {
        found.push(chosen.clone());
    }
    found.sort_by(|a, b| b.modified.cmp(&a.modified).then_with(|| b.name.cmp(&a.name)));
    let total = found.len();
    // 고른 파일보다 최근에 고친 버전 수. 목록을 자르기 전에 센다.
    let newer = found.iter().position(|entry| entry.id == chosen.id).unwrap_or(0);
    found.truncate(LIMIT);
    Ok(json!({"title": title, "entries": found, "total": total, "newer": newer}))
}

// 이름 속 버전 번호(마지막 것): v2 · Ver 1.2 · Rev.3 · R1
static NUMBER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)(?:^|[^a-z0-9])(?:v|ver|version|rev|r)[. ]?(\d{1,4}(?:\.\d{1,4})*)(?:$|[^0-9a-z])").unwrap());
// 3차 수정 · 2차안. ‘3차원’처럼 다른 낱말이면 쓰지 않는다.
static ROUND: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(\d{1,3})\s*차(?:\s*(?:수정|검토|보완|개정|초안|제출|본|안)|$|[^가-힣])").unwrap());
// 이름 끝의 (2)
static COUNT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[(\[](\d{1,3})[)\]]\s*$").unwrap());
static ANY_DATE: LazyLock<Regex> = LazyLock::new(|| Regex::new(DATE).unwrap());

// 같은 폴더에서 앞부분(prefix)이 같은 이름들의 번호 가운데 가장 큰 값. unit은 번호 바로 뒤에 와야 하는 글자다.
fn largest(prefix: &str, unit: Option<char>, siblings: &[String]) -> u64 {
    let prefix = normalize(prefix);
    let numbers = siblings.iter().filter_map(|name| {
        let rest = name.strip_prefix(prefix.as_str())?;
        let digits = rest.len() - rest.trim_start_matches(|c: char| c.is_ascii_digit()).len();
        let after = rest[digits..].trim_start().chars().next();
        (digits <= 4 && (unit.is_none() || unit == after)).then(|| rest[..digits].parse().ok())?
    });
    numbers.max().unwrap_or(0)
}

// 날짜를 오늘로 바꾼다. 자릿수와 구분자는 원래 표기를 따른다.
fn today_like(old: &str, today: NaiveDate) -> String {
    let (year, month, day) = (today.year(), today.month(), today.day());
    let groups: Vec<&str> = old.split(|c: char| !c.is_ascii_digit()).filter(|part| !part.is_empty()).collect();
    if let [digits] = groups[..] {
        return match digits.len() {
            8 => format!("{year}{month:02}{day:02}"),
            6 => format!("{:02}{month:02}{day:02}", year % 100),
            _ => format!("{month:02}{day:02}"),
        };
    }
    // 숫자 묶음만 차례로 바꾸고 사이의 글자(-, ., 년, 월)는 그대로 둔다.
    let mut values = vec![month, day];
    if groups.len() == 3 {
        values.insert(0, if groups[0].len() == 2 { year as u32 % 100 } else { year as u32 });
    }
    let (mut out, mut rest) = (String::new(), old);
    for (group, value) in groups.iter().zip(values) {
        let at = rest.find(group).unwrap_or(0);
        out.push_str(&rest[..at]);
        out.push_str(&format!("{value:0width$}", width = group.len()));
        rest = &rest[at + group.len()..];
    }
    out + rest
}

// 다음 버전 이름(확장자 제외). 버전 번호가 있으면 하나 올리고 그 뒤의 날짜를 오늘로 바꾼다.
// 번호가 없으면 날짜를 오늘로 바꾸고, 날짜도 없거나 이미 오늘이면 _v2를 붙인다.
// siblings는 같은 폴더의 소문자 이름들이다. v2를 골라도 v5가 이미 있으면 v6을 만든다.
fn next_stem(stem: &str, today: NaiveDate, siblings: &[String]) -> String {
    let number = NUMBER.captures_iter(stem).last().map(|found| (found, None))
        .or_else(|| ROUND.captures_iter(stem).last().map(|found| (found, Some('차'))))
        .or_else(|| COUNT.captures(stem).map(|found| (found, Some(')'))));
    if let Some((number, unit)) = number.and_then(|(found, unit)| Some((found.get(1)?, unit))) {
        // 1.2처럼 나뉜 번호는 마지막 자리만 올린다. 앞자리 0은 그대로 둔다(09 → 10, 007 → 008).
        let start = number.start() + number.as_str().rfind('.').map_or(0, |at| at + 1);
        let (before, digits) = (&stem[..start], &stem[start..number.end()]);
        let next = digits.parse().unwrap_or(0).max(largest(before, unit, siblings)) + 1;
        let after = ANY_DATE.replace(&stem[number.end()..], |found: &regex::Captures| today_like(&found[0], today));
        return format!("{before}{next:0width$}{after}", width = digits.len());
    }
    let date = ANY_DATE.find_iter(stem).last().map(|found| found.range()).or_else(|| MONTH_DAY.captures(stem).and_then(|found| found.get(2)).map(|found| found.range()));
    if let Some(range) = date {
        let next = format!("{}{}{}", &stem[..range.start], today_like(&stem[range.clone()], today), &stem[range.end..]);
        if next != stem {
            return next;
        }
    }
    format!("{stem}_v2")
}

// 비어 있는 다음 버전 이름을 찾는다. v3이 이미 있으면 v4를 쓴다.
pub fn next_name(source: &Path, today: NaiveDate) -> Result<String, String> {
    let name = source.file_name().ok_or("파일명이 없습니다.")?.to_string_lossy().into_owned();
    let mut current = stem(&name, source.is_dir()).to_owned();
    let extension = &name[current.len()..];
    let siblings: Vec<String> = std::fs::read_dir(source.parent().ok_or("상위 폴더가 없습니다.")?)
        .map_err(|error| error.to_string())?
        .flatten()
        .map(|item| normalize(&item.file_name().to_string_lossy()))
        .collect();
    for _ in 0..1000 {
        current = next_stem(&current, today, &siblings);
        let next = format!("{current}{extension}");
        crate::operations::validate_name(&next)?;
        if std::fs::symlink_metadata(source.with_file_name(&next)).is_err() {
            return Ok(next);
        }
    }
    Err("다음 버전 이름을 만들 수 없습니다.".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    // 이름에서 떼어 낸 문서 이름이 같은지 본다.
    fn same(names: &[&str]) {
        let keys: Vec<String> = names.iter().map(|name| key(&title(&normalize(name)))).collect();
        assert!(keys.windows(2).all(|pair| pair[0] == pair[1]), "{:?}", names.iter().zip(&keys).collect::<Vec<_>>());
    }

    #[test]
    fn versions_of_one_document_share_a_title() {
        same(&[
            "사업계획서", "사업계획서_v1", "사업계획서 v1.2", "사업계획서v3", "사업계획서_Ver.2", "사업계획서-rev3", "사업계획서_최종", "사업계획서최종본",
            "사업계획서_최종_수정", "사업계획서_최종수정", "사업계획서_진짜최종".replace("진짜", "최").as_str(), "사업계획서(1)", "사업계획서 (2)", "사업계획서 사본", "사업계획서 - 복사본 (3)",
            "사업계획서_20260301", "사업계획서_260301", "사업계획서 2026-03-01", "사업계획서_0315", "사업계획서(0315)", "20260301_사업계획서", "[최종] 사업계획서",
            "사업 계획서_2차 수정", "사업계획서_3차안", "사업계획서_검토", "사업계획서(제출용)", "사업계획서_20260301_1530", "사업계획서_v2_20260301_최종(2)", "사업계획서 초안", "사업계획서_draft", "사업계획서_FINAL",
        ]);
    }

    #[test]
    fn different_documents_keep_different_titles() {
        let titles = ["계약", "계약 변경", "계약 검토", "2025 예산", "2026 예산", "월간보고_2026-03", "월간보고_2026-04", "dev2", "dev3", "ABC-123-MD-045", "ABC-123-MD-0101", "첨부_1", "첨부_2", "3차원 모델", "회의록 제3차 정기"];
        let keys: Vec<String> = titles.iter().map(|name| key(&title(&normalize(name)))).collect();
        for (i, first) in keys.iter().enumerate() {
            assert!(keys[i + 1..].iter().all(|second| second != first), "{} {first}", titles[i]);
        }
        // 표시만으로 된 이름은 그대로 둔다.
        assert_eq!(title("20260301"), "20260301");
        assert_eq!(title("v2"), "v2");
    }

    #[test]
    fn next_version_raises_the_number_or_sets_today() {
        let today = NaiveDate::from_ymd_opt(2026, 12, 26).unwrap();
        for (old, new) in [
            ("계획서_v2", "계획서_v3"), ("계획서v9", "계획서v10"), ("계획서_v09", "계획서_v10"), ("계획서 Ver 1.2", "계획서 Ver 1.3"), ("도면-Rev.3", "도면-Rev.4"), ("도면_R1_승인", "도면_R2_승인"),
            ("제안서 3차 수정", "제안서 4차 수정"), ("계획서 (2)", "계획서 (3)"), ("계획서_v2_최종", "계획서_v3_최종"),
            ("보고서_20260301", "보고서_20261226"), ("보고서_260301", "보고서_261226"), ("보고서 2026-03-01", "보고서 2026-12-26"), ("보고서 26.3.1", "보고서 26.12.26"), ("보고서_0301", "보고서_1226"),
            ("2026년 3월 1일 보고", "2026년 12월 26일 보고"), ("20260301 보고", "20261226 보고"),
            // 번호가 있으면 번호가 버전이다. 번호 앞의 날짜(회의 날짜)는 그대로 두고 뒤의 날짜만 바꾼다.
            ("회의록_20260301_v2", "회의록_20260301_v3"), ("계획서_v2_20260301", "계획서_v3_20261226"),
            ("계획서", "계획서_v2"), ("보고서_20261226", "보고서_20261226_v2"), ("3차원 모델", "3차원 모델_v2"), ("dev2", "dev2_v2"),
        ] {
            assert_eq!(next_stem(old, today, &[]), new, "{old}");
        }
    }

    #[test]
    fn next_name_skips_versions_that_already_exist() {
        let temp = tempfile::tempdir().unwrap();
        let today = NaiveDate::from_ymd_opt(2026, 12, 26).unwrap();
        for name in ["계획서_v2.hwp", "계획서_v5_최종.hwp", "제안서 1차.hwp", "제안서 3차 수정.hwp", "제안서 2026년.hwp", "안내문.hwp", "보고서_20260301.hwp", "보고서_20261226.hwp"] {
            std::fs::write(temp.path().join(name), "x").unwrap();
        }
        for (old, new) in [("계획서_v2.hwp", "계획서_v6.hwp"), ("제안서 1차.hwp", "제안서 4차.hwp"), ("안내문.hwp", "안내문_v2.hwp"), ("보고서_20260301.hwp", "보고서_20261226_v2.hwp")] {
            assert_eq!(next_name(&temp.path().join(old), today).unwrap(), new);
        }
    }
}
