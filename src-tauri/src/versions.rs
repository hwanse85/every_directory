// 같은 문서의 버전 모으기와 다음 버전 이름. 이름에서 버전·날짜·사본 표시를 떼어 낸 ‘문서 이름’이 같으면 같은 문서로 본다.
use crate::{
    model::{Entry, Location},
    search::normalize,
    store::Engine,
    table::{extension, letters, Record, TEMPORARY},
};
use chrono::{Datelike, NaiveDate};
use regex::{Captures, Regex};
use serde_json::{json, Value};
use std::{
    collections::{HashMap, HashSet},
    ops::Range,
    path::{Path, PathBuf},
    sync::LazyLock,
};
use unicode_normalization::UnicodeNormalization;

// 한 번에 보여 주는 버전 수
const LIMIT: usize = 200;
// 이름이 비슷해 확인이 필요한 파일을 보여 주는 수
const SIMILAR: usize = 10;
// 형식이 달라도 같은 문서로 보는 확장자 묶음. PDF는 어느 묶음이든 함께 보여 준다.
const FAMILIES: [&str; 4] = ["hwp hwpx hwt doc docx docm odt rtf", "xls xlsx xlsm xlsb csv ods cell", "ppt pptx pptm pps ppsx odp show", "dwg dxf dgn"];
// 날짜 표기
const DATE: &str = concat!(
    r"(?:(?:19|20)\d{2}(?:0[1-9]|1[0-2])(?:0[1-9]|[12]\d|3[01])",                                   // 20260301
    r"|(?:19|20)\d{2}_(?:0[1-9]|1[0-2])_(?:0[1-9]|[12]\d|3[01])",                                   // 2026_03_01
    r"|[123]\d(?:0[1-9]|1[0-2])(?:0[1-9]|[12]\d|3[01])",                                            // 260301
    r"|(?:19|20)?\d{2}- ?(?:1[0-2]|0?[1-9])- ?(?:3[01]|[12]\d|0?[1-9])",                            // 2026-03-01
    r"|(?:19|20)?\d{2}\. ?(?:1[0-2]|0?[1-9])\. ?(?:3[01]|[12]\d|0?[1-9])",                          // 26.3.1 · 2026. 3. 1
    r"|(?:(?:19|20)?\d{2}년\s*)?(?:1[0-2]|0?[1-9])월\s*(?:3[01]|[12]\d|0?[1-9])일)",                 // 2026년 3월 1일
);
// 버전·상태 표시. 구분자 없이 한글 바로 뒤에 붙어 있어도 표시로 본다.
const MARK: &str = concat!(
    r"v[. _]?(?:\d{1,2}|0\d\d|(?:19|20)?\d{6})(?:\.\d+)*[a-z]?",                                     // v2 · v1.2 · v20260301 (V101은 밸브 번호일 수 있다)
    r"|(?:ver|version|rev)[. _]?\d+(?:\.\d+)*[a-z]?|(?:ver|version|rev)[. _][a-z]|rev[a-z]",        // Ver 2 · Rev.3 · Rev.A
    r"|[(\[](?:\d{1,3}|안)[)\]]|(?:의\s*)?(?:사본|복사본|copy)[\s(]*\d*",                              // (1) · (안) · 복사본 (2)
    r"|(?:(?:이게|진짜|찐|정말|레알|리얼)[\s_]*)*최+종(?:본|안|판)?(?:\d*|[\s_-]\d{1,2})",            // 최종2 · 최종_2 · 최최종 · 진짜진짜 최종본
    r"|재?수정(?:본|안|판)\d*|재?수정\d+|재?수정(?:본|안|판)?[\s_-]\d{1,2}",                          // 수정본 · 수정2 · 수정_2
    r"|(?:초안|초고|(?:v|(?:real|last)[\s_])?final|draft)(?:\d*|[\s_#-]\d{1,2})|\d(?:st|nd|rd|th)\s?(?:draft|version|revision|edition)",   // 초안 · final2 · draft#1 · 2nd draft
    r"|(?:개정|검토|보완|확정|교정|완성|제출|배포|승인|서명|날인|결재|스캔|인쇄)(?:본|안|판)\d*",      // 확정안 · 제출본
    r"|(?:개정\s*)?제?\d{1,2}[차판]\s*(?:수정|검토|보완|개정|초|제출|최종)*(?:본|안)?",                // 2차 수정 · 제3판
);
// 구분자가 앞에 있을 때만 표시로 보는 말
const LOOSE: &str = r"r\d{1,3}|재?수정|자동\s?(?:저장|복구)(?:됨|본)?|auto\s?-?(?:saved?|recover(?:ed)?)|최신(?:본|판|버전)?|(?:백업|backup|bak|old|new)\d*|구버전|신버전|복사|(?:이게|진짜)?\s?마지막(?:본|안)?\d*";
// 밑줄·괄호 뒤에서만 떼는 말. ‘계약 변경’처럼 문서 이름의 일부일 수 있다.
const STRICT: &str = concat!(
    r"(?:재?검토|보완|개정|변경|확정|완성|재?제출|배포|승인|결재|서명|날인|직인|재?작성|재?수정|재?발송|재?송부|공유|인쇄|출력|스캔|교정|편집|취합|정정|조정|현행화|업데이트)(?:본|안|판|용|중|완료|완|요청)?\d*",
    r"|(?:회의|발표|보고|보관|참고|게시|심의|상정|이사회|공청회|설명회)용|(?:작업|진행)중|작업(?:본|용)|완료?|원[본안]|[초재\d]교|임시(?:저장)?|[가시]안\d*|진짜|찐|정말|이게",
    r"|[가-힣]{0,4}(?:신고|납품|준공|심의|심사|협의|발표|투고|접수|게재|보고|보관|등록|최초|기존|이전|현행)(?:본|안)|(?:최종\s?)?성과품|[구신](?:본|안|판|양식)?|초판|대외비|비공개",   // 신고본 · 성과품 · 구/신
    r"|(?:(?:19|20)\d{2}년?|전부|일부|전면|[a-z])\s?개정(?:본|안|판)?|(?:보완|수정|최종)\s?(?:제출|작성)(?:본|안|용)?|(?:최종|잠정)\s?합의(?:본|안)?",
    r"|(?:내부|외부|사내|사전)\s?(?:검토|회람|협의)(?:본|안|용)?|(?:의견\s?(?:수렴|취합|조회)|회람)(?:본|안|용|중)?",   // 내부 검토용 · 의견수렴
    r"|(?:재?검토|수정|보완|피드백|지적|자문)?\s*(?:의견|사항|내용)?\s*반영(?:본|안|중|완료)?\d*",                          // 검토의견 반영
    r"|rev|revised|updated?|clean|redlined?|tracked|marked|signed|approved|reviewed|submitted|sent|closed|executed|execution(?:\s?(?:version|copy))?|wip|latest|fin",
    // 누가 고치고 보았는지: 김과장 수정 · 재무팀 확인 · 법무 의견 반영. ‘기획팀 회신’ · ‘설계팀 의견’은 저마다 낸 다른 문서라 넣지 않는다.
    r"|(?:[가-힣]{0,4}(?:팀장|부장|과장|차장|실장|처장|국장|계장|본부장|센터장|소장|원장|교장|교감|대리|주임|이사|상무|전무|사장|변호사|변리사|회계사|노무사|세무사)(?:님)?|c[a-z]o",
    r"|[가-힣a-z\d]{2,8}(?:팀|실|처|본부|센터|사업부|위원회|총회|이사회)|(?:총무|인사|재무|회계|구매|영업|기획|생산|품질|설계|시설|안전|전산|홍보|감사|관리|행정|교무|간호|연구|개발|기술)[부과]",
    r"|법무|발주자|고객사?|상대방|본사|현장|협력사|감리|시공사|설계사|자문|임원|노조|pm)\s*",
    r"(?:(?:검토|수정|확인|승인|결재|보완|취합|협의)(?:본|안|용|중|완료)?|(?:(?:검토|수정|확인|보완|의견|지시|요청|회신|피드백|코멘트|사항|내용)\s*)+반영(?:본|안|중|완료)?)",
);
// 밑줄·괄호 바로 뒤에 무엇을 고쳤는지, 언제 것인지 적은 말: _예산수정 · _감리지적반영 · (심사후)
const CHANGED: &str = r"(?:[가-힣a-z\d]{1,8}\s?){0,2}(?:수정|반영|정정|현행화|첨삭|상정)(?:본|안|중|완료|완|요청)?\d*|[가-힣]{0,6}(?:검토|심사|심의|수렴|협의|반영|수정|변경|개정|보완|결재|승인|교정|편집|디자인)\s?[전후]";
// 버전 번호나 ‘최종’ · ‘수정’ 바로 뒤에 적은 사람: 계획서_v2_김대리
const PERSON: &str = r"[가-힣]{1,4}\s?(?:대리|과장|차장|부장|팀장|주임|사원|선임|책임|수석|이사|상무|전무|실장|본부장|소장|원장|사장)(?:님)?";
// 쓰는 곳이 다르거나 답으로 쓴 글이라 내용도 다른 문서
const USE: &str = r"(?:내부|외부|대외|고객)용|회신(?:본|안|문|서)?";

// 0301 · 3.1처럼 날짜일 수도 번호일 수도 있는 숫자
const DAY: &str = r"(?:0[1-9]|1[0-2])(?:0[1-9]|[12]\d|3[01])|\d{1,2}\.\d{1,2}";
// 날짜 뒤에 붙는 말: 20260301 기준 · 3월 1일자
const AS_OF: &str = r"(?:기준|현재|시행|적용|일?자)";

// ‘어느 것인지’를 뜻하는 번호: 급여대장_2603 · 매출현황_3월 · 제안서_2안. 이름이 비슷한 파일을 찾을 때만 뗀다.
const COUNTED: &str = r"제?\d{1,6}\s?(?:년|월|분기|주차?|회차?|호기?|기|안|권|부|차시)?";

// 이름 끝의 표시 하나. turn은 ‘260301_2’처럼 날짜 뒤에 적은 순번 앞의 구분자다.
static TAIL: LazyLock<Regex> = LazyLock::new(|| Regex::new(&format!(r"(?i)(?P<gap>[\s_\-.,+~·(\[]*)(?:(?:(?P<date>{DATE})(?:[-_ ]\d{{4}}(?:\d{{2}})?|(?P<turn>[-_])\d{{1,2}})?|(?P<day>{DAY})(?:[-_]\d{{1,2}})?)(?:\.?\s?{AS_OF})?|(?P<mark>{MARK})|(?P<loose>{LOOSE})|(?P<strict>{STRICT})|(?P<use>{USE})|(?P<person>{PERSON}))[\s)\].★☆※!]*$|\s*[_\-(\[]\s*(?P<changed>{CHANGED})[\s)\].]*$|[\s_\-]+(?P<count>{COUNTED})$")).unwrap());
// 이름 앞의 날짜와 ‘[최종]’ · ‘★최종’ · ‘사본 - ’ 같은 표시
static HEAD: LazyLock<Regex> = LazyLock::new(|| Regex::new(&format!(r"(?i)^(?:{DATE}[\s_\-.]+|[(\[](?:{DATE}|{MARK}|{LOOSE}|{STRICT})[)\]][\s_\-.]*|[★☆※]+\s*(?:{MARK}|{LOOSE}|{STRICT})[★☆※\s_\-.]+|(?:(?:진짜|찐)?최+종|수정|초안|사본|복사본)\d*\s*[_\-]+\s*|(?:사본|복사본|copy of)\s+)")).unwrap());
// 날짜나 차수가 버전이 아니라 ‘어느 것인지’를 뜻하는 문서. 날마다·건마다 새로 쓴다.
static SERIES: LazyLock<Regex> = LazyLock::new(|| Regex::new(concat!(
    r"(?i)주간|월간|일일|일간|정기|월말|[일주월]별|(?:^|\D)분기\s?(?:보고|실적|점검|결산)|기성\s?(?:검사|청구|신청|내역|실적|금|고)",
    r"|meeting|minutes|screenshot|receipt|invoice|daily|weekly|monthly|purchase.?order|expense|timesheet|payslip|packing.?list|test.?report|(?:",
    // 회의·보고·기록
    r"(?:회의|미팅|면담|간담회|협의회|이사회|위원회|조회)(?:록|자료|안건|결과|보고서?)?|(?:업무|현황|동향|상황|작업|근무|출장|사고|장애|고장|불량|부적합)\s?보고서?|(?:경위|사유|시말|복명)서",
    r"|일지|일보|주보|월보|기록[부지표]?|(?:연구|실험|강의)\s?노트|소식지|뉴스레터|스크랩|클리핑|인계부|(?:폐기물|전자)\s?인계서|(?:순회|일상|야간|불시)\s?점검|보도\s?자료|공지(?:사항|문)?|스크린샷|캡처|녹음|녹화|사진(?:대지|첩)?",
    // 시험·점검 결과와 명단
    r"|성적서|(?:시험|시운전|점검|검사|검진|측정|조사|설문|평가|심사|면접|분석|진단|훈련|교육|방문|상담)\s?결과[서표지]?|검수서?|조서|실사|집계표?|(?:점검|검사|조사|평가|채점|근무|당직|배차)표|체크리스트|식단표?|명단|(?:명|서명|출석)부",
    // 거래와 비용
    r"|영수증|세금\s?계산서|(?:거래|납품|급여|임금|이용|경비|지급|카드)\s?명세[서표]?|(?:급여|출입|방문객?)\s?대장|전표|송장|(?:발주|주문|청구|납품|고지)서|(?:경비|여비|출장비|교통비|카드|급여)\s?정산서?",
    r"|(?:사용|이용|거래|이체|입출금|입금|출금|지출|결제|구매|발주|주문|납품|입고|출고|지급|매출|매입|판매|배송|반품|수리|통화)\s?내역서?",
    // 신청·통보·증명
    r"|신청서?|(?:요청|요구|결의|신고|지시|허가|증명)서|품의서?|의뢰서?|기안[문서]?|공문|협조[전문]|통[지보]서?|위임장|접수|확인[서증]|(?:접수|인수|반출|반입|입고|출고|입금|이체|송금|외출|출입|수료)증",
    r")(?:$|[^가-힣])",
)).unwrap());
// 차수가 ‘몇 번째 일인지’를 뜻하는 말: 합동점검_1차 · 변경계약서(2차). 날짜는 버전으로 본다.
static EVENT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?:계약|협약|입찰|공고|공모|모집|채용|면접|교육|연수|훈련|세미나|워크[숍샵]|시험|평가|점검|검사|감사|측정|조사|설문|출장|발주|납품|입고|출고|선적|지급|설계\s?변경)서?$").unwrap());
// 고쳐 가며 쓰는 문서. ‘정기점검 절차서_20260301’의 날짜는 버전이다.
static KEPT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?:절차|지침|규정|기준|표준|시방|설명|안내|매뉴얼|양식|서식|템플릿)서?$|제안\s?요청서|(?:사업|과제|연구|지원|공모|인증|특허)\s?신청서").unwrap());
// 제2차처럼 차수만 적은 표시. ‘2차 수정’은 아니다.
static NTH: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[(\[]?제?\d{1,2}차[)\]]?[\s_\-.]*$").unwrap());
// 뒤의 3.1이 날짜가 아니라 번호인 문서: 절차서_3.1 · 설계기준_3.2
static CHAPTER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?:절차|지침|규정|기준|표준|시방|설명|매뉴얼)서?$|(?:부록|첨부|별첨|별표|그림|버전|\d\s*[장절편])$").unwrap());
// 두 자리 연도로 적은 날짜: 260301 · 26.3.1 · 26년 3월 1일
static SHORT_YEAR: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(\d{2})(?:\d{4}$|\D+\d{1,2}\D+\d)").unwrap());
// v20260301처럼 날짜 앞에 붙은 버전 표시
static VERSION_WORD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)(?:^|[^a-z0-9])(?:v|ver|version|rev)\.?$").unwrap());

// 날짜처럼 보여도 문서 번호의 일부(4500260301 · A-260301)일 수 있는지 앞 글자로 판단한다.
fn numbered(before: &str, date: &str) -> bool {
    let joined = before.ends_with(|c: char| c.is_ascii_alphanumeric()) && !VERSION_WORD.is_match(before);
    joined || SHORT_YEAR.is_match(date) && before.strip_suffix('-').is_some_and(|rest| rest.ends_with(|c: char| c.is_ascii_alphanumeric()))
}

// 날짜(차수면 nth)가 다르면 다른 문서인지 본다.
fn series(name: &str, nth: bool) -> bool {
    let name = name.trim_end_matches(|c: char| !c.is_alphanumeric());
    (SERIES.is_match(name) || nth && EVENT.is_match(name)) && !KEPT.is_match(name)
}

// 이름 끝의 표시 하나를 떼어 낸다. 표시가 아니면 None이다.
// 회의록_제2차 · 절차서_3.1 · 점검표_내부용처럼 다른 문서임을 뜻하는 표시는 남긴다. all이면 그런 표시까지 뗀다.
fn strip(rest: &str, all: bool) -> Option<&str> {
    let found = TAIL.captures(rest)?;
    let (gap, before) = (found.name("gap").map_or("", |gap| gap.as_str()), &rest[..found.get(0)?.start()]);
    let last = before.chars().last()?;
    let part = |name: &str| found.name(name).map(|part| part.as_str());
    let nth = part("mark").is_some_and(|mark| NTH.is_match(mark));
    let when = nth || part("date").or(part("day")).or(part("person")).is_some();
    let chapter = part("day").is_some_and(|day| day.contains('.')) && CHAPTER.is_match(before);
    if !all && (part("use").or(part("count")).is_some() || chapter || when && series(before, nth)) {
        return None;
    }
    let fits = if let Some(date) = found.name("date") {
        // 12-03-04-05처럼 같은 구분자로 이어 적은 숫자는 문서 번호다.
        !numbered(&rest[..date.start()], date.as_str()) && !part("turn").is_some_and(|gap| date.as_str().contains(gap))
    } else if part("person").is_some() {
        // ‘평가표_1차_김과장’ · ‘인수인계서_김대리’처럼 사람마다 다른 문서일 수 있어, 버전 번호나 ‘최종’ · ‘수정’ 뒤에서만 뗀다.
        let marked = |found: Captures| found.name("loose").is_some() || found.name("mark").is_some_and(|mark| !NTH.is_match(mark.as_str()));
        return strip(before, all).filter(|_| TAIL.captures(before).is_some_and(marked)).map(|_| before);
    } else if let Some(mark) = found.name("mark") {
        // dev2 · ABC1처럼 영문·숫자에 바로 붙은 글자는 이름의 일부다.
        !gap.is_empty() || !last.is_ascii_alphanumeric() || mark.as_str().starts_with(['(', '['])
    } else if part("changed").or(part("count")).is_some() {
        true
    } else if part("loose").is_some() {
        !gap.is_empty()
    } else if part("strict").or(part("use")).is_some() {
        gap.contains(['_', '-', '(', '['])
    } else {
        // 0301은 한글 이름 뒤에서만, 3.1은 밑줄·괄호 뒤에서만 날짜로 본다. ‘그림 3.1’ · ‘접수번호 1203’은 번호다.
        let near = if found["day"].contains('.') { "_([" } else { "_([ " };
        ('가'..='힣').contains(&last) && gap.contains(|c| near.contains(c)) && !before.ends_with("번호")
    };
    // 앞에도 표시가 있으면 이어서 적은 표시로 본다: 최종 확정 · v2최종 · v2_0301
    (fits || strip(before, all).is_some()).then_some(before)
}

// 표시를 떼어도 될 만큼 이름이 남는지 본다.
fn named(rest: &str) -> bool {
    key(rest).chars().count() >= 2
}

// 이름 끝에 이어 적은 표시를 모두 뗀 앞부분
fn body(stem: &str, all: bool) -> &str {
    let mut rest = stem;
    while let Some(next) = strip(rest, all).filter(|next| named(next)) {
        rest = next;
    }
    rest
}

// 확장자를 뺀 이름에서 버전·날짜·사본 표시를 떼어 낸 문서 이름을 구한다. all이면 다른 문서임을 뜻하는 날짜·차수까지 뗀다.
fn title(stem: &str, all: bool) -> String {
    let mut rest = body(stem, all);
    while let Some(next) = HEAD.find(rest).map(|found| found.end()).filter(|end| named(&rest[*end..])) {
        let (head, tail) = rest.split_at(next);
        let nth = NTH.is_match(head);
        if !all && (nth || ANY_DATE.is_match(head)) && series(tail, nth) {
            break;
        }
        rest = tail;
    }
    rest.trim_matches(|c: char| c.is_whitespace() || "_-.,+~·".contains(c)).to_owned()
}

// 띄어쓰기·구분자 차이를 없앤 비교용 이름
fn key(title: &str) -> String {
    title.chars().filter(|c| c.is_alphanumeric()).collect()
}

// 확장자를 뺀 이름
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

// 이름 끝에 밑줄·괄호로 덧붙인 말을 하나, 둘 뺀 비교용 이름: 판매계획_부산_김대리 → 판매계획부산 · 판매계획. 덧붙인 말이 없으면 마지막 낱말을 뺀다.
fn shorter(title: &str) -> Vec<String> {
    let cuts = |marks: &str| title.char_indices().filter(|(_, c)| marks.contains(*c)).map(|(at, _)| at).collect::<Vec<_>>();
    let ends = Some(cuts("_-([")).filter(|ends| !ends.is_empty()).unwrap_or_else(|| cuts(" ").split_off(cuts(" ").len().saturating_sub(1)));
    let mut names: Vec<String> = ends.iter().rev().map(|end| key(&self::title(&title[..*end], true))).filter(|name| name.chars().count() >= 2 && *name != key(title)).collect();
    names.dedup();
    names.truncate(2);
    names
}

// 밑줄·괄호로 덧붙인 마지막 말을 뺀 비교용 이름: 개정안_학생회의견 → 개정안. 덧붙인 말이 없으면 None이다.
fn trunk(title: &str) -> Option<String> {
    let end = title.rfind(['_', '-', '(', '['])?;
    Some(key(&self::title(&title[..end], true))).filter(|name| name.chars().count() >= 2)
}

// 이름에서 날짜와 차수를 떼어, 떼어 낸 것과 나머지를 비교용으로 돌려준다. ‘2차 수정’의 차수는 고친 횟수이므로 떼지 않는다.
fn apart(name: &str) -> (String, String) {
    static WHEN: LazyLock<Regex> = LazyLock::new(|| Regex::new(&format!(r"(?i){DATE}|제?\d{{1,2}}차(?P<round>\s*(?:수정|검토|보완|개정|초|제출|최종|본|안))?|(?P<left>^|[^a-z\d.])(?P<day>{DAY})(?P<right>$|[^a-z\d.])")).unwrap());
    let (name, mut when) = (normalize(name), String::new());
    let rest = WHEN.replace_all(&name, |found: &Captures| {
        if found.name("round").is_some() {
            return found[0].to_owned();
        }
        when += found.name("day").map_or(&found[0], |day| day.as_str());
        let edge = |name: &str| found.name(name).map_or("", |edge| edge.as_str());
        format!("{} {}", edge("left"), edge("right"))
    });
    let rest = key(&rest);
    (key(&when), rest)
}

// 두 이름의 날짜나 차수가 달라, 고친 버전인지 날마다 새로 쓴 문서인지 이름만으로 알 수 없는지 본다.
// 양쪽에 다른 표시도 있으면(계획서_v1_0301 · 계획서_v2_0305) 고쳐 가며 쓴 버전으로 본다.
fn unsure(first: &str, second: &str) -> bool {
    let ((when, rest), (other, remainder)) = (apart(first), apart(second));
    let bare = |name: &str, rest: &str| rest == key(&normalize(&title(name, true)));
    when != other && (rest == remainder || !when.is_empty() && !other.is_empty() && (bare(first, &rest) || bare(second, &remainder)))
}

// 고른 파일과 같은 문서의 버전을 연결 폴더 전체와 지금 폴더에서 찾아 최신순으로 돌려준다.
// 날짜·차수나 이름 뒤에 붙은 말이 달라 같은 문서인지 알 수 없는 파일은 similar에 따로 담는다.
pub fn list(engine: &Engine, location: &Location) -> Result<Value, String> {
    let chosen = crate::quick_access::entry(engine, location)?;
    let directory = chosen.kind == "directory";
    let name: String = stem(&chosen.name, directory).nfc().collect();
    let title = title(&name, false);
    // 표시를 모두 뗀 이름(base)은 같은 문서든 비슷한 문서든 차례대로 들어 있으므로, 그런 이름만 자세히 비교한다.
    let whole = normalize(&self::title(&name, true));
    let (key, base, shorter, trunk) = (key(&normalize(&title)), key(&whole), shorter(&whole), trunk(&whole));
    let shortest = shorter.last().unwrap_or(&base);
    let bits = letters(shortest);
    // 종류가 같고 이름에 고른 문서의 이름이 들었는지 본다.
    let like = |name: &str, folder: bool, extension: &str| folder == directory && (directory || related(&chosen.extension, extension)) && self::key(stem(name, folder)).contains(shortest);
    // 같은 문서면 0, 고른 이름에 다른 말이 더 붙은 파일은 1, 덜 붙은 파일은 2, 붙은 말이 서로 다른 파일은 3이다.
    let compare = |name: &str| {
        let stem = stem(name, directory);
        let long = self::key(stem).contains(&base);
        if long && self::key(&self::title(stem, false)) == key {
            return Some(0);
        }
        let whole = self::title(stem, true);
        let found = self::key(&whole);
        if long && found.starts_with(&base) {
            Some(1)
        } else if shorter.contains(&found) {
            Some(2)
        } else {
            (trunk.is_some() && self::trunk(&whole) == trunk).then_some(3)
        }
    };
    // 방금 만들었거나 색인하지 않은 폴더의 파일도 빠지지 않게 지금 폴더는 디스크에서 읽어 앞에 둔다.
    let folder = Location { root_id: chosen.root_id.clone(), path: chosen.parent.clone() };
    let mut candidates = engine.list(&folder).unwrap_or_default();
    candidates.retain(|entry| !crate::visibility::temporary(&entry.name) && like(&normalize(&entry.name), entry.kind == "directory", &entry.extension));
    // 비슷한 이름이 수만 개면 비교가 오래 걸린다. 그동안 검색이 기다리지 않게, 색인을 쥐고는 후보만 추린다.
    for table in &engine.store.lock().unwrap().index.tables {
        let close = |record: &&Record| record.flags & TEMPORARY == 0 && bits & !record.letters == 0 && like(record.lower(), record.directory(), record.extension());
        candidates.extend(table.records.iter().filter(close).map(|record| table.entry(record)));
    }
    // 연결 폴더가 겹치거나 ‘이 PC’에서 고르면 같은 파일이 두 번 나온다. 고른 파일이 있는 쪽의 것을 남긴다.
    let mut bases: HashMap<String, PathBuf> = HashMap::new();
    let mut file = |entry: &Entry| {
        let base = || engine.root_by_id(&entry.root_id).map(|root| crate::file_clipboard::path_text(Path::new(&root.absolute_path)).into()).unwrap_or_default();
        bases.entry(entry.root_id.clone()).or_insert_with(base).join(&entry.path)
    };
    candidates.sort_by_key(|entry| entry.root_id != chosen.root_id);
    let mut seen = HashSet::new();
    candidates.retain(|entry| seen.insert(file(entry)));
    let (mut found, mut near): (Vec<Entry>, Vec<(u8, Entry)>) = (vec![], vec![]);
    for entry in candidates {
        match compare(&normalize(&entry.name)) {
            Some(0) => found.push(entry),
            Some(rank) => near.push((rank, entry)),
            None => {}
        }
    }
    if found.iter().all(|entry| entry.id != chosen.id) {
        found.push(chosen.clone());
    }
    found.sort_by(|a, b| b.modified.cmp(&a.modified).then_with(|| b.name.cmp(&a.name)));
    // ‘견적서_업체이름’처럼 붙은 말만 다른 파일이 많으면 대상마다 따로 쓴 문서다.
    if near.iter().filter(|(rank, _)| *rank == 3).count() > SIMILAR {
        near.retain(|(rank, _)| *rank < 3);
    }
    near.sort_by_key(|(rank, entry)| (*rank, std::cmp::Reverse(entry.modified)));
    let similar: Vec<Entry> = near.into_iter().map(|(_, entry)| entry).take(SIMILAR).collect();
    let total = found.len();
    // 고른 파일보다 최근에 고친 버전 수. 목록을 자르기 전에 센다.
    let newer = found.iter().position(|entry| entry.id == chosen.id).unwrap_or(0);
    found.truncate(LIMIT);
    let dated = newer > 0 && unsure(stem(&found[0].name, directory), &name);
    Ok(json!({"title": title, "entries": found, "total": total, "newer": newer, "dated": dated, "similar": similar}))
}

// 이름 속 버전 번호: v2 · Ver 1.2 · Rev.3 · R1
static NUMBER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)(?:^|[^a-z0-9])(?P<word>v|ver|version|rev|r)[. _]?(?P<number>\d{1,4}(?:\.\d{1,4})*)").unwrap());
// 도면의 Rev.A
static LETTER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)(?:^|[^a-z0-9])rev[. _]?([a-y])(?:$|[^0-9a-z])").unwrap());
// 3차 수정 · 2차안 · 제3판. ‘3차원’처럼 다른 낱말이면 쓰지 않는다.
static ROUND: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?P<number>\d{1,3})\s*(?P<unit>[차판])(?:\s*(?:수정|검토|보완|개정|초안|제출|최종|본|안)|$|[^가-힣])").unwrap());
// 최종2 · 최종_2 · 수정본3 · final2
static ENDING: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)(?:최종|수정|초안|검토|보완|개정|확정|시안|final|draft)(?:본|안|판)?[\s_-]?(?P<number>\d{1,3})(?:$|[^0-9a-z가-힣])").unwrap());
// 이름 끝의 (2)
static COUNT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[(\[](?P<number>\d{1,3})(?P<unit>[)\]])\s*$").unwrap());
static ANY_DATE: LazyLock<Regex> = LazyLock::new(|| Regex::new(DATE).unwrap());
// ‘보고서_0315’처럼 이름 끝에 적은 월일 네 자리
static MONTH_DAY: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?:^|[가-힣])[\s_(]+((?:0[1-9]|1[0-2])(?:0[1-9]|[12]\d|3[01]))[\s)]*$").unwrap());

// 이름 속의 날짜들. 문서 번호·전화번호·프로그램 버전일 수 있는 숫자는 빼므로, 새 이름을 지을 때 번호를 바꾸지 않는다.
fn dates(text: &str, today: NaiveDate) -> impl Iterator<Item = Range<usize>> + '_ {
    ANY_DATE.find_iter(text).filter(move |found| {
        // 두 자리 연도는 최근 10년 안일 때만 날짜로 본다(10.3.1은 프로그램 버전일 때가 많다).
        let recent = SHORT_YEAR.captures(found.as_str()).is_none_or(|year| (-1..=10).contains(&(today.year() - 2000 - year[1].parse::<i32>().unwrap_or(0))));
        recent && !text[found.end()..].starts_with(|c: char| c.is_ascii_digit()) && !numbered(&text[..found.start()], found.as_str())
    }).map(|found| found.range())
}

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

// 이름 속 마지막 날짜를 오늘로 바꾼다. 날짜가 없으면 None이다.
fn renew(text: &str, today: NaiveDate) -> Option<String> {
    let range = dates(text, today).last().or_else(|| MONTH_DAY.captures(text)?.get(1).map(|found| found.range()))?;
    Some(format!("{}{}{}", &text[..range.start], today_like(&text[range.clone()], today), &text[range.end..]))
}

// Rev.A의 다음 글자. 같은 폴더에 Rev.C까지 있으면 D로 만든다.
fn next_letter(stem: &str, siblings: &[String]) -> Option<String> {
    let letter = LETTER.captures_iter(stem).last()?.get(1)?;
    let prefix = normalize(&stem[..letter.start()]);
    let used = siblings.iter().filter_map(|name| {
        let mut rest = name.strip_prefix(prefix.as_str())?.chars();
        let used = rest.next().filter(char::is_ascii_lowercase)?;
        (!rest.next().is_some_and(|c| c.is_ascii_alphanumeric())).then_some(used)
    });
    let last = used.chain(letter.as_str().to_ascii_lowercase().chars()).max().filter(|last| *last < 'z')?;
    let next = (last as u8 + 1) as char;
    let next = if letter.as_str().starts_with(|c: char| c.is_ascii_uppercase()) { next.to_ascii_uppercase() } else { next };
    Some(format!("{}{next}{}", &stem[..letter.start()], &stem[letter.end()..]))
}

// 이름 가운데 있어도 버전이 분명한 번호인지 본다: Ver2_보고서 · 도면_Rev.3_계통도 · 계획서_v2_홍길동
fn clearly_version(stem: &str, found: &Captures) -> bool {
    match &found["word"] {
        "r" | "R" => false,
        // 대문자 V와 자릿수가 많은 번호는 밸브 번호(V101)일 수 있다.
        word @ ("v" | "V") => {
            let digits = found["number"].split('.').next().map_or(0, str::len);
            found[0].starts_with('_') && stem[found.get(0).unwrap().end()..].starts_with('_') && digits <= if word == "v" { 2 } else { 1 }
        }
        _ => true,
    }
}

// 다음 버전 이름(확장자 제외). 버전 번호가 있으면 하나 올리고 그 뒤의 날짜를 오늘로 바꾼다.
// 번호가 없으면 날짜를 오늘로 바꾸고, 날짜도 없거나 이미 오늘이면 _v2를 붙인다.
// siblings는 같은 폴더의 소문자 이름들이다. v2를 골라도 v5가 이미 있으면 v6을 만든다.
fn next_stem(stem: &str, today: NaiveDate, siblings: &[String]) -> String {
    // 이름 끝에 적은 표시가 시작하는 자리. ‘1차 계통 설계기준’ · ‘V101 점검표’의 앞 번호는 문서 이름이므로 올리지 않는다.
    let body = body(stem, false);
    let tail = if TAIL.find(body).is_some_and(|mark| mark.start() == 0) { 0 } else { body.len() };
    let marked = |found: &Captures| found.name("number").is_some_and(|number| number.start() >= tail);
    // v20260301의 2026처럼 뒤에 글자가 이어지는 숫자는 번호가 아니다.
    let whole = |found: &Captures| !stem[found.get(0).unwrap().end()..].starts_with(|c: char| c.is_ascii_alphanumeric());
    let number = NUMBER.captures_iter(stem).filter(|found| whole(found) && (marked(found) || clearly_version(stem, found))).last()
        .or_else(|| ROUND.captures_iter(stem).filter(marked).last())
        .or_else(|| ENDING.captures_iter(stem).filter(marked).last())
        .or_else(|| COUNT.captures(stem).filter(marked));
    if let Some(found) = number {
        let (number, unit) = (found.name("number").unwrap(), found.name("unit").and_then(|unit| unit.as_str().chars().next()));
        // 1.2처럼 나뉜 번호는 마지막 자리만 올린다. 앞자리 0은 그대로 둔다(09 → 10, 007 → 008).
        let start = number.start() + number.as_str().rfind('.').map_or(0, |at| at + 1);
        let (before, digits, after) = (&stem[..start], &stem[start..number.end()], &stem[number.end()..]);
        let next = digits.parse().unwrap_or(0).max(largest(before, unit, siblings)) + 1;
        return format!("{before}{next:0width$}{}", renew(after, today).unwrap_or(after.to_owned()), width = digits.len());
    }
    next_letter(stem, siblings).or_else(|| renew(stem, today).filter(|next| next != stem)).unwrap_or_else(|| format!("{stem}_v2"))
}

// 비어 있는 다음 버전 이름을 찾는다. v3이 이미 있으면 v4를 쓴다.
pub fn next_name(source: &Path, today: NaiveDate) -> Result<String, String> {
    // 맥에서 만든 이름은 한글 자모가 나뉘어 있어, 합친 뒤에야 ‘3월’ · ‘2차’를 읽을 수 있다.
    let name: String = source.file_name().ok_or("파일명이 없습니다.")?.to_string_lossy().nfc().collect();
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
        crate::operations::derived_name(&next)?;
        if std::fs::symlink_metadata(source.with_file_name(&next)).is_err() {
            return Ok(next);
        }
    }
    Err("다음 버전 이름을 만들 수 없습니다.".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    // 비교할 때 쓰는 문서 이름
    fn document(name: &str) -> String {
        key(&title(&normalize(name), false))
    }

    #[test]
    fn versions_of_one_document_share_a_title() {
        for name in [
            "사업계획서_v1", "사업계획서 v1.2", "사업계획서v3", "사업계획서_Ver.2", "사업계획서-rev3", "사업계획서_Rev.A", "사업계획서_v20260301", "사업계획서_R1", "사업계획서_v2b",
            // 최종의 여러 표기
            "사업계획서_최종", "사업계획서최종본", "사업계획서_최종2", "사업계획서_최최종", "사업계획서_진짜최종", "사업계획서_진짜진짜최종", "사업계획서진짜최종", "사업계획서_진짜_최종", "사업계획서_최종진짜", "사업계획서_찐최종", "사업계획서_최종_진짜최종",
            "사업계획서_최종_수정", "사업계획서_최종수정", "사업계획서_최종수정본", "사업계획서_최종_수정2", "사업계획서_최종(수정)", "사업계획서_최종(수정2)", "사업계획서_최종 확정", "사업계획서_최종_최종", "사업계획서_이게진짜최종", "사업계획서_마지막", "사업계획서_v2최종",
            "사업계획서_final", "사업계획서_FINAL2", "사업계획서_final_v2", "사업계획서_final(1)", "사업계획서_draft",
            // 고친 표시
            "사업계획서_수정", "사업계획서_수정1", "사업계획서 수정2", "사업계획서_수정본2", "사업계획서수정본", "사업계획서_재수정", "사업 계획서_2차 수정", "사업계획서_3차안", "사업계획서_1차수정본", "사업계획서_제3판", "사업계획서 초안", "사업계획서_초안2",
            "사업계획서_검토", "사업계획서_검토중", "사업계획서_검토완료", "사업계획서_검토의견 반영", "사업계획서_의견반영", "사업계획서_팀장님 검토", "사업계획서_부장님수정", "사업계획서_작성중",
            // 쓰임새
            "사업계획서(제출용)", "사업계획서_제출용_최종", "사업계획서_제출본", "사업계획서_인쇄용", "사업계획서_보고용", "사업계획서_배포본", "사업계획서_서명본", "사업계획서_원본", "사업계획서_백업2", "사업계획서_old", "사업계획서_최신버전",
            // 사본
            "사업계획서(1)", "사업계획서 (2)", "사업계획서 사본", "사업계획서의 사본", "사업계획서 - 복사본 (3)", "사업계획서 복사본 2", "사업계획서 copy", "사본 - 사업계획서", "복사본 사업계획서", "Copy of 사업계획서",
            // 날짜
            "사업계획서_20260301", "사업계획서_260301", "사업계획서 2026-03-01", "사업계획서_2026_03_01", "사업계획서(2026. 3. 1.)", "사업계획서_26.3.1", "사업계획서_3.1", "사업계획서_0315", "사업계획서(0315)", "사업계획서_3월1일", "사업계획서_20260301_1530",
            "사업계획서_v2_0301", "사업계획서_0301_v2", "사업계획서_v2_20260301_최종(2)", "20260301_사업계획서", "[최종] 사업계획서", "(최종)사업계획서", "최종_사업계획서", "[수정2]사업계획서",
            // 표시 뒤에 띄어 적은 번호와, 누가 검토했는지 적은 표시
            "사업계획서_v001", "사업계획서_최종_2", "사업계획서_최종본 3", "사업계획서_수정_2", "사업계획서_final_2", "사업계획서_작업본", "사업계획서_법무검토", "사업계획서_법무팀 의견 반영", "사업계획서_발주처 검토의견 반영", "사업계획서_본사확인", "사업계획서_김과장 수정", "사업계획서_재무팀확인", "사업계획서_v2_김대리",
            "사업계획서(안)", "사업계획서(안)_수정", "사업계획서_ver_2", "사업계획서_rev", "사업계획서_v2_clean", "사업계획서_real final", "사업계획서_vFinal", "사업계획서_updated", "사업계획서_업데이트", "사업계획서_재송부", "사업계획서_내부검토용", "사업계획서_의견수렴", "사업계획서_신고본",
            "사업계획서_최종성과품", "사업계획서_일부개정안", "사업계획서_변경후", "사업계획서_구", "사업계획서_(신)", "사업계획서(대외비)", "사업계획서_이게마지막", "사업계획서_예산수정", "사업계획서_감리지적 반영", "사업계획서_의견수렴후", "사업계획서_검토전", "사업계획서_현행화", "사업계획서_2026개정", "사업계획서_최종합의", "사업계획서_Ver.B",
            "사업계획서 (자동 저장됨)", "사업계획서 (Autosaved)", "★최종 사업계획서", "★최종★_사업계획서", "사업계획서_최종!!", "사업계획서_초고", "사업계획서_원안", "사업계획서_2교", "사업계획서 DRAFT#2", "사업계획서 2nd draft", "사업계획서_WIP", "사업계획서_B개정", "사업계획서_심사본", "사업계획서_이사회상정", "사업계획서_노조협의", "사업계획서_교정전", "사업계획서_수정_최부장",
            // 날짜 뒤의 순번과 기준일 표시
            "사업계획서_260301_1", "사업계획서_260301-2", "사업계획서_260301 기준", "사업계획서(2026.03.01. 현재)", "사업계획서_2026.3.1시행", "사업계획서_3월 1일자",
        ] {
            assert_eq!(document(name), "사업계획서", "{name}");
        }
        for name in ["report(1)", "report (2)", "Report_v3", "report-rev.B", "Report_2026-03-01", "report_260301", "copy of report"] {
            assert_eq!(document(name), "report", "{name}");
        }
        // 화면에는 원래 대소문자로 보인다.
        assert_eq!(title("Project Plan_v2", false), "Project Plan");
        // 회의록도 같은 날짜의 수정본은 같은 문서다.
        for name in ["회의록_20260301_v2", "회의록_20260301_최종", "회의록_20260301(1)", "회의록_20260301_2차 수정"] {
            assert_eq!(document(name), "회의록20260301", "{name}");
        }
        // 고쳐 가며 쓰는 문서는 이름에 ‘정기’ · ‘주간’이 있어도 날짜가 버전이다.
        for (name, base) in [("정기점검 절차서_20260301", "정기점검절차서"), ("주간보고 양식(260301)", "주간보고양식"), ("20260301_주간보고 양식", "주간보고양식"), ("구조계산서_20260301", "구조계산서"), ("기술명세서_20260301", "기술명세서"), ("1분기 실적보고_20260401", "1분기실적보고"), ("제안요청서(RFP)_20260301", "제안요청서rfp"), ("연구과제 신청서_260301", "연구과제신청서"), ("용역계약서_260301", "용역계약서"), ("휴가신청서 양식_260301", "휴가신청서양식"), ("실행예산서(2차)", "실행예산서"), ("교육결과보고_260301", "교육결과보고")] {
            assert_eq!(document(name), base, "{name}");
        }
    }

    #[test]
    fn different_documents_keep_different_titles() {
        let names = [
            "계약", "계약 변경", "계약 검토", "2025 예산", "2026 예산", "월간보고_2026-03", "월간보고_2026-04", "월간보고_2026.05", "dev2", "dev3", "ABC-123-MD-045", "ABC-123-MD-0101", "첨부_1", "첨부_2", "3차원 모델", "회의록 제3차 정기",
            // 문서 번호
            "발주서 4500260315", "발주서 4500260316", "세금계산서_2026012345", "세금계산서_2026012346", "도면_A2111301", "도면_A2111302", "MD-A-260301", "MD-A-260302", "공문_2026-0301", "공문_2026-0302",
            // 사람·언어·장 번호가 다르면 다른 문서다.
            "근로계약서_홍길동", "근로계약서_김철수", "안내문_영문", "안내문_국문", "그림 3.1", "그림 3.2", "(3.1) 개요", "(3.2) 개요", "업종", "업", "주민등록초본", "주민등록등본",
            // 날짜나 차수가 ‘어느 것인지’를 뜻하는 문서
            "회의록_제1차", "회의록_제2차", "회의록_20260301", "회의록_20260308", "20260301_팀 회의", "20260308_팀 회의", "[제1차] 이사회 안건", "[제2차] 이사회 안건", "주간보고_20260301", "주간보고_20260308", "주간보고_3.1", "주간보고_3.8", "주간보고(0301)", "주간보고(0308)",
            "분기 실적_20260331", "분기 실적_20260630", "안전점검 일지_260301", "안전점검 일지_260302", "영수증_3월1일", "영수증_3월2일", "스크린샷 2026-03-01", "스크린샷 2026-03-02", "출장보고서_20260301", "출장보고서_20260302",
            // 쓰는 곳·절 번호·기기 번호가 다른 문서
            "설비점검_내부용", "설비점검_외부용", "질의서", "질의서_회신", "기성검사_1차", "기성검사_2차", "절차서_3.1", "절차서_3.2", "설계기준_4.1", "설계기준_4.2", "점검표_V101", "점검표_V102", "1차 계통 설계기준", "2차 계통 설계기준",
            // 부서마다 낸 회신·의견, 양쪽이 낸 안, 새로 맺은 계약
            "수요조사", "수요조사_기획팀 회신", "수요조사_인사팀 회신", "수요조사(총무과 회신)", "의견조회_설계팀 의견", "의견조회_시공팀의견", "의견조회_법무팀 검토의견", "자료제출_감사실 요청", "자료제출_기획실 요청", "추진실적_기획팀 보고", "추진실적_영업팀 보고",
            "계약서_당사안", "계약서_상대방안", "임대차계약서", "임대차계약서_갱신", "안내문_사내 공유용", "안내문_외부 배포용",
            // 날마다·건마다 새로 쓰는 문서와, 몇 번째 일인지를 적은 문서
            "발주서_20260301", "발주서_20260308", "거래명세표_260301", "거래명세표_260308", "법인카드 사용내역_260301", "법인카드 사용내역_260401", "시험성적서_0301", "시험성적서_0308", "점검결과_0301", "점검결과_0308", "휴가신청서_0301", "휴가신청서_0308",
            "출입자 명단(0301)", "출입자 명단(0308)", "현장 점검표_3.1", "현장 점검표_3.8", "민원 회신_접수번호 1203", "민원 회신_접수번호 1207", "업무보고_3.1", "업무보고_3.8", "변경계약서(1차)", "변경계약서(2차)", "합동점검_1차", "합동점검_2차", "260301_공문", "260308_공문",
            // 사람·쓰임이 다른 문서와 숫자로 된 문서 번호
            "출입대장_0406", "출입대장_0407", "순회점검 0824", "순회점검 0831", "평가표_1차_김과장", "평가표_1차_박과장", "인수인계서_김대리", "인수인계서_박과장", "제안서_1안", "제안서_2안", "시험_결과확인", "시험", "목록 12-03-04-05", "목록 12-03-04-06",
        ];
        for (index, first) in names.iter().enumerate() {
            for second in &names[index + 1..] {
                assert_ne!(document(first), document(second), "{first} · {second}");
            }
        }
        // 표시만으로 된 이름은 그대로 둔다.
        for name in ["20260301", "v2", "최종", "수정2", "(1)"] {
            assert_eq!(title(name, false), name);
        }
        // 표시를 모두 뗀 이름은 같아서 ‘이름이 비슷한 다른 파일’로 보여 줄 수 있다.
        for (name, base) in [("회의록_제1차", "회의록"), ("20260301_팀 회의", "팀회의"), ("주간보고_3.1", "주간보고"), ("설비점검_내부용", "설비점검"), ("질의서_회신", "질의서"), ("기성검사_2차", "기성검사"), ("절차서_3.1", "절차서")] {
            assert_eq!(key(&title(name, true)), base, "{name}");
        }
    }

    // 날짜나 차수가 다르면, 한쪽에 ‘수정’ 같은 표시가 더 붙었어도 고친 버전이라고 단정하지 않는다.
    #[test]
    fn different_dates_may_be_different_documents() {
        for (first, second) in [
            ("자금 현황_250303", "자금 현황_250304"), ("자금 현황_250303", "자금 현황_250304_수정"), ("환율표_250303", "환율표_250304 (1)"), ("협상 결과_1차", "협상 결과_2차_수정"),
            ("20260301_운영계획", "20260308_운영계획_최종"), ("운영계획", "운영계획_3.1"), ("출석 확인_0303", "출석 확인_0310"),
        ] {
            assert!(unsure(first, second) && unsure(second, first), "{first} · {second}");
        }
        // 같은 날짜의 수정본과, 버전 번호나 고친 횟수를 적은 이름은 버전이다.
        for (first, second) in [
            ("자금 현황_250303", "자금 현황_250303_수정"), ("계획서_v1_260301", "계획서_v2_260305"), ("계획서_초안_0301", "계획서_최종_0305"), ("제안서_1차 수정", "제안서_2차 수정"), ("제안서_1차안", "제안서_2차안"),
            ("계획서", "계획서_260301_최종"), ("계획서_v2", "계획서_v3"),
        ] {
            assert!(!unsure(first, second) && !unsure(second, first), "{first} · {second}");
        }
    }

    #[test]
    fn next_version_raises_the_number_or_sets_today() {
        let today = NaiveDate::from_ymd_opt(2026, 12, 26).unwrap();
        for (old, new) in [
            ("계획서_v2", "계획서_v3"), ("계획서v9", "계획서v10"), ("계획서_v09", "계획서_v10"), ("계획서 Ver 1.2", "계획서 Ver 1.3"), ("도면-Rev.3", "도면-Rev.4"), ("도면_R1_승인", "도면_R2_승인"), ("도면_R1_v2", "도면_R1_v3"),
            ("도면_Rev.A", "도면_Rev.B"), ("도면 rev b_승인", "도면 rev c_승인"),
            ("제안서 3차 수정", "제안서 4차 수정"), ("설계기준_제2판", "설계기준_제3판"), ("계획서 (2)", "계획서 (3)"), ("계획서_v2_최종", "계획서_v3_최종"), ("계획서_v2최종", "계획서_v3최종"),
            ("계획서_최종2", "계획서_최종3"), ("계획서_수정본3", "계획서_수정본4"), ("report_final2", "report_final3"), ("계획서_진짜최종", "계획서_진짜최종_v2"),
            ("보고서_20260301", "보고서_20261226"), ("보고서_260301", "보고서_261226"), ("보고서 2026-03-01", "보고서 2026-12-26"), ("보고서 26.3.1", "보고서 26.12.26"), ("보고서(2026. 3. 1.)", "보고서(2026. 12. 26.)"), ("보고서_0301", "보고서_1226"),
            ("2026년 3월 1일 보고", "2026년 12월 26일 보고"), ("20260301 보고", "20261226 보고"), ("보고서_v20260301", "보고서_v20261226"),
            // 번호가 있으면 번호가 버전이다. 번호 앞의 날짜(회의 날짜)는 그대로 두고 뒤의 날짜만 바꾼다.
            ("회의록_20260301_v2", "회의록_20260301_v3"), ("계획서_v2_20260301", "계획서_v3_20261226"), ("계획서_v2(260301)", "계획서_v3(261226)"), ("계획서_v2_0301", "계획서_v3_1226"),
            // 이름 앞이나 가운데의 번호는 문서 이름의 일부다. 버전이 분명한 것만 올린다.
            ("1차 계통 설계기준", "1차 계통 설계기준_v2"), ("1차 계통 설계기준_2차", "1차 계통 설계기준_3차"), ("제3차 정기회의 결과보고", "제3차 정기회의 결과보고_v2"), ("회의록_제1차", "회의록_제1차_v2"), ("V101 점검표", "V101 점검표_v2"), ("펌프_V101_점검표", "펌프_V101_점검표_v2"), ("점검표_V101", "점검표_V101_v2"),
            ("R1 구역 배치도", "R1 구역 배치도_v2"), ("A동_R1_배치도", "A동_R1_배치도_v2"), ("계획서_v2_홍길동", "계획서_v3_홍길동"), ("계획서_v2_홍길동_20260301", "계획서_v3_홍길동_20261226"), ("Ver2_보고서", "Ver3_보고서"), ("도면_Rev.3_계통도", "도면_Rev.4_계통도"), ("도면_Rev.A_계통도", "도면_Rev.B_계통도"),
            ("계획서_최종_2", "계획서_최종_3"), ("계획서_v001", "계획서_v002"), ("v2", "v3"), ("최종2", "최종3"),
            ("계획서_ver_2", "계획서_ver_3"), ("도면_rev_a", "도면_rev_b"), ("계획서_v2_김대리", "계획서_v3_김대리"), ("운영계획(안)", "운영계획(안)_v2"), ("조직도_260301 기준", "조직도_261226 기준"),
            ("계획서", "계획서_v2"), ("보고서_20261226", "보고서_20261226_v2"), ("3차원 모델", "3차원 모델_v2"), ("dev2", "dev2_v2"), ("초안12월", "초안12월_v2"),
            // 문서 번호·전화번호·프로그램 버전의 숫자는 날짜처럼 보여도 바꾸지 않는다.
            ("세금계산서_2026012345", "세금계산서_2026012345_v2"), ("발주서 4500260315", "발주서 4500260315_v2"), ("도면_A2111301", "도면_A2111301_v2"), ("공문_설계-2612011234", "공문_설계-2612011234_v2"),
            ("견적_010-2611-1234", "견적_010-2611-1234_v2"), ("9-111-N-401-001", "9-111-N-401-001_v2"), ("MD-A-260301", "MD-A-260301_v2"), ("공문_2026-0301", "공문_2026-0301_v2"), ("설치 안내_10.3.1", "설치 안내_10.3.1_v2"), ("부품 99-45-78", "부품 99-45-78_v2"),
        ] {
            assert_eq!(next_stem(old, today, &[]), new, "{old}");
        }
    }

    #[test]
    fn next_name_skips_versions_that_already_exist() {
        let temp = tempfile::tempdir().unwrap();
        let today = NaiveDate::from_ymd_opt(2026, 12, 26).unwrap();
        for name in ["계획서_v2.hwp", "계획서_v5_최종.hwp", "제안서 1차.hwp", "제안서 3차 수정.hwp", "제안서 2026년.hwp", "안내문.hwp", "보고서_20260301.hwp", "보고서_20261226.hwp", "도면 Rev.A.dwg", "도면 Rev.C_승인.dwg", "도면 Rev.Zone.dwg"] {
            std::fs::write(temp.path().join(name), "x").unwrap();
        }
        for (old, new) in [("계획서_v2.hwp", "계획서_v6.hwp"), ("제안서 1차.hwp", "제안서 4차.hwp"), ("안내문.hwp", "안내문_v2.hwp"), ("보고서_20260301.hwp", "보고서_20261226_v2.hwp"), ("도면 Rev.A.dwg", "도면 Rev.D.dwg")] {
            assert_eq!(next_name(&temp.path().join(old), today).unwrap(), new);
        }
        // 맥에서 만들어 한글 자모가 나뉜 이름도 날짜와 차수를 읽고, 새 이름은 합친 글자로 짓는다.
        for (old, new) in [("2026년 3월 1일 회의.hwp", "2026년 12월 26일 회의.hwp"), ("견적서 2차 수정.hwp", "견적서 3차 수정.hwp")] {
            let old: String = old.nfd().collect();
            std::fs::write(temp.path().join(&old), "x").unwrap();
            assert_eq!(next_name(&temp.path().join(&old), today).unwrap(), new);
        }
        let long = format!("{}.hwp", "가".repeat(251));
        assert!(next_name(&temp.path().join(long), today).unwrap_err().contains("너무 깁니다"));
    }
}
