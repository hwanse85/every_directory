// 업무 문서 읽기 시험: 한글·오피스 문서의 글과 표, 읽지 못하는 이유, 망가진 파일을 확인한다.
use every_directory_lib::{
    content,
    document::{self, Block, Document},
};
use serde_json::json;
use std::{
    io::{Read, Write},
    path::{Path, PathBuf},
};

// 저장소에 둔 시험 문서의 내용
fn sample(name: &str) -> Vec<u8> {
    let data = std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/documents").join(name)).unwrap();
    if !name.ends_with(".gz") {
        return data;
    }
    let mut out = vec![];
    flate2::read::GzDecoder::new(&data[..]).read_to_end(&mut out).unwrap();
    out
}

// 임시 폴더에 파일을 만들고 읽는다.
fn read_bytes(dir: &Path, name: &str, data: &[u8]) -> Document {
    let path = dir.join(name);
    std::fs::write(&path, data).unwrap();
    read(&path)
}
fn read(path: &Path) -> Document {
    document::read(path, path.extension().unwrap().to_str().unwrap(), 256 * 1024, 300).unwrap()
}

// 압축 문서(docx 등)를 만든다.
fn zipped(dir: &Path, name: &str, parts: &[(&str, &str)]) -> PathBuf {
    let path = dir.join(name);
    let mut writer = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
    for (inner, xml) in parts {
        writer.start_file(*inner, zip::write::SimpleFileOptions::default()).unwrap();
        writer.write_all(xml.as_bytes()).unwrap();
    }
    writer.finish().unwrap();
    path
}

fn text(value: &str) -> Block {
    Block::Text { text: value.into() }
}
fn title(value: &str) -> Block {
    Block::Title { text: value.into() }
}
fn table(rows: &[&[&str]]) -> Block {
    Block::Table { rows: rows.iter().map(|row| row.iter().map(|cell| cell.to_string()).collect()).collect() }
}

// 한글 문서의 표식(암호 2, 배포용 4)을 켠 사본을 만든다.
fn with_flag(flag: u8) -> Vec<u8> {
    let mut data = sample("report.hwp");
    let at = data.windows(17).position(|part| part == b"HWP Document File").unwrap();
    data[at + 36] |= flag;
    data
}

#[test]
fn reads_hangul_text_tables_and_first_page() {
    let dir = tempfile::tempdir().unwrap();
    let read = read_bytes(dir.path(), "보고서.hwp", &sample("report.hwp"));
    assert_eq!(read.notice, None);
    assert_eq!(
        read.blocks,
        [
            text("설계 검토 보고서\n문서번호\tABC-123 개정-2"),
            table(&[&["검토 항목", ""], &["배관", "적합\n재확인"], &["밸브", "안쪽\n표"]]),
            text("계약 해지 조건은 붙임을 참고한다.\n끝."),
        ]
    );
    assert!(read.image.unwrap().starts_with(b"\x89PNG"));
}

#[test]
fn explains_why_a_document_cannot_be_read() {
    let dir = tempfile::tempdir().unwrap();
    let notice = |name: &str, data: &[u8]| read_bytes(dir.path(), name, data).notice.unwrap_or_default();
    assert!(notice("암호.hwp", &with_flag(2)).contains("암호가 걸린"));
    // 배포용 문서는 잠그지 않고 넣어 둔 첫 장 글만 보여 준다.
    let shared = read_bytes(dir.path(), "배포.hwp", &with_flag(4));
    assert!(shared.notice.unwrap().contains("배포용"));
    assert!(matches!(&shared.blocks[0], Block::Text { text } if text.starts_with("설계 검토 보고서")));
    // 암호를 건 docx·xlsx는 압축이 아니라 복합 파일이고, 안에 EncryptedPackage가 있다.
    let mut locked = sample("report.hwp");
    let wide = |text: &str| text.encode_utf16().flat_map(u16::to_le_bytes).collect::<Vec<u8>>();
    let at = locked.windows(20).position(|part| part == wide("FileHeader")).unwrap();
    let name = wide("EncryptedPackage");
    locked[at..at + name.len()].copy_from_slice(&name);
    locked[at + 64] = name.len() as u8 + 2;
    assert!(notice("암호.docx", &locked).contains("암호가 걸린"));
    // 문서 보안 프로그램은 파일 전체를 감싸 원래 형식의 표시가 사라진다.
    let wrapped: Vec<u8> = b"SECURED\x00\x01\x02".iter().copied().chain((0..4000u32).map(|n| (n * 31 % 251) as u8)).collect();
    for name in ["잠김.hwp", "잠김.docx", "잠김.xls", "잠김.pptx", "잠김.pdf"] {
        assert!(notice(name, &wrapped).contains("보안 프로그램"), "{name}");
    }
    assert!(notice("옛날.hwp", b"HWP Document File V3.00 \x1a\x01\x02").contains("한글 97 이전"));
    assert!(notice("이름만.docx", b"%PDF-1.7\n").contains("실제 형식이 다른"));
    assert!(notice("잠김.txt", &wrapped).contains("보안 프로그램"));
    assert!(notice("도면.dwg", &wrapped).contains("볼 수 없는 형식"));
    assert!(notice("깨짐.xlsx", b"PK\x03\x04broken").contains("손상"));
    // 빈 파일과 멀쩡한 PDF에는 안내가 없다.
    assert_eq!(notice("빈 문서.hwp", b""), "");
    assert_eq!(notice("정상.pdf", b"%PDF-1.7\n"), "");
}

#[test]
fn reads_legacy_office_files() {
    let dir = tempfile::tempdir().unwrap();
    let doc = read_bytes(dir.path(), "계약.doc", &sample("contract.doc"));
    assert_eq!(doc.blocks, [text("용역 계약 검토\n계약 해지 조건을 정리한 예시 문서입니다. 문서번호 ABC-123\n구분\t내용\t비고\n해지\t30일 전 통보\t서면\n위약금\t계약금의 10%\t협의\n끝으로 “특약” 항목 – 별도 합의")]);
    let xls = read_bytes(dir.path(), "정산.xls", &sample("settlement.xls"));
    assert_eq!(
        xls.blocks,
        [
            title("정산"),
            table(&[&["일자", "항목", "금액", "비율"], &["2026-03-02", "출장비", "1,234,567", "12.5%"], &["2026-03-15", "회의비", "45,000", "50.0%"], &["", "합계", "1,279,567", ""]]),
            title("참고"),
            text("계약 해지 위약금 산정 기준"),
        ]
    );
    // 긴 시트는 앞부분만 보여 주고, 다음 시트는 이어서 읽는다.
    let short = document::read(&dir.path().join("정산.xls"), "xls", 256 * 1024, 2).unwrap();
    assert_eq!((&short.blocks[2..], short.truncated), (&xls.blocks[2..], true));
    assert!(matches!(&short.blocks[1], Block::Table { rows } if rows.len() == 2));
    // 공백만 든 줄은 빈 줄이라 줄 수에 넣지 않는다. 표본의 제목 줄을 같은 길이의 공백으로 바꿔 본다.
    let utf16 = |text: &str| text.encode_utf16().flat_map(u16::to_le_bytes).collect::<Vec<u8>>();
    let mut spaced = sample("settlement.xls");
    for word in ["일자", "항목", "금액", "비율"] {
        let at = spaced.windows(4).position(|bytes| bytes == utf16(word)).unwrap();
        spaced[at..at + 4].copy_from_slice(&utf16("  "));
    }
    assert!(matches!(&read_bytes(dir.path(), "공백.xls", &spaced).blocks[1], Block::Table { rows } if rows.len() == 3 && rows[0][1] == "출장비"));
    let ppt = read_bytes(dir.path(), "발표.ppt", &sample("slides.ppt.gz"));
    assert_eq!(ppt.blocks, [text("분기 실적 보고\n계약 해지 일정 안내\n다음 계획\n3월 착수 회의\n글 상자 메모")]);
}

#[test]
fn reads_word_and_hangul_xml() {
    let dir = tempfile::tempdir().unwrap();
    let docx = zipped(
        dir.path(),
        "계약.docx",
        &[
            (
                "word/document.xml",
                r#"<w:document><w:body>
                <w:p><w:pPr><w:tabs><w:tab w:val="left" w:pos="720"/></w:tabs></w:pPr><w:r><w:t>계약 </w:t></w:r><w:r><w:t>해지 &amp; 위약금</w:t></w:r><w:r><w:tab/><w:t>제1조</w:t></w:r></w:p>
                <w:p><w:del><w:r><w:delText>지운 글</w:delText></w:r></w:del><mc:AlternateContent><mc:Choice><w:t>글 상자</w:t></mc:Choice><mc:Fallback><w:t>글 상자</w:t></mc:Fallback></mc:AlternateContent></w:p>
                <w:tbl><w:tr><w:tc><w:tcPr><w:gridSpan w:val="2"/></w:tcPr><w:p><w:r><w:t>제목 칸</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>비고</w:t></w:r></w:p></w:tc></w:tr>
                <w:tr><w:tc><w:p/></w:tc><w:tc><w:p><w:r><w:t>가</w:t></w:r></w:p><w:tbl><w:tr><w:tc><w:p><w:r><w:t>안쪽</w:t></w:r></w:p></w:tc></w:tr></w:tbl></w:tc><w:tc><w:p><w:r><w:t>나</w:t></w:r></w:p></w:tc></w:tr></w:tbl>
                <w:tbl><w:tr><w:tc><w:p><w:r><w:t>상자 하나</w:t></w:r></w:p></w:tc></w:tr></w:tbl></w:body></w:document>"#,
            ),
            ("word/header1.xml", "<w:hdr><w:p><w:r><w:t>문서번호 ABC-123</w:t></w:r></w:p></w:hdr>"),
            ("word/header2.xml", "<w:hdr><w:p><w:r><w:t>문서번호 ABC-123</w:t></w:r></w:p></w:hdr>"),
        ],
    );
    assert_eq!(
        read(&docx).blocks,
        [
            text("계약 해지 & 위약금\t제1조\n글 상자"),
            table(&[&["제목 칸", "", "비고"], &["", "가\n안쪽", "나"]]),
            text("상자 하나"),
            title("머리말·꼬리말·각주"),
            text("문서번호 ABC-123"),
        ]
    );
    let cell = |row: usize, column: usize, text: &str| format!(r#"<hp:tc><hp:subList><hp:p><hp:run><hp:t>{text}</hp:t></hp:run></hp:p></hp:subList><hp:cellAddr colAddr="{column}" rowAddr="{row}"/><hp:cellSpan colSpan="1" rowSpan="1"/></hp:tc>"#);
    // 세로로 합친 칸 때문에 둘째 줄에는 첫 칸이 없다.
    let section = format!(
        "<hs:sec><hp:p><hp:run><hp:t>설계<hp:tab/>검토</hp:t></hp:run></hp:p><hp:p><hp:run><hp:tbl><hp:tr>{}{}</hp:tr><hp:tr>{}</hp:tr></hp:tbl></hp:run></hp:p></hs:sec>",
        cell(0, 0, "배관"),
        cell(0, 1, "적합"),
        cell(1, 1, "재확인")
    );
    let hwpx = zipped(dir.path(), "검토.hwpx", &[("Contents/section0.xml", &section), ("Contents/section1.xml", "<hs:sec><hp:p><hp:run><hp:t>둘째 구역</hp:t></hp:run></hp:p></hs:sec>"), ("Preview/PrvImage.png", "첫 장 그림")]);
    let opened = read(&hwpx);
    assert_eq!(opened.blocks, [text("설계\t검토"), table(&[&["배관", "적합"], &["", "재확인"]]), text("둘째 구역")]);
    assert_eq!(opened.image.as_deref(), Some("첫 장 그림".as_bytes()));
    let locked = zipped(dir.path(), "암호.hwpx", &[("Contents/section0.xml", "???"), ("META-INF/manifest.xml", "<odf:encryption-data/>")]);
    assert!(read(&locked).notice.unwrap().contains("암호가 걸린"));
}

#[test]
fn reads_spreadsheet_values_as_shown_in_excel() {
    let dir = tempfile::tempdir().unwrap();
    let rows: String = (10..400).map(|n| format!(r#"<row r="{n}"><c r="A{n}"><v>{n}</v></c></row>"#)).collect();
    let xlsx = zipped(
        dir.path(),
        "정산.xlsx",
        &[
            ("xl/workbook.xml", r#"<workbook><workbookPr/><sheets><sheet name="정산 &amp; 확인" sheetId="1" r:id="rId2"/><sheet name="메모" sheetId="2" state="hidden" r:id="rId1"/></sheets></workbook>"#),
            ("xl/_rels/workbook.xml.rels", r#"<Relationships><Relationship Id="rId1" Target="worksheets/sheet1.xml"/><Relationship Id="rId2" Target="/xl/worksheets/sheet2.xml"/></Relationships>"#),
            ("xl/sharedStrings.xml", "<sst><si><t>항목</t></si><si><r><t>출장</t></r><r><t>비</t></r><rPh><t>덧말</t></rPh></si></sst>"),
            ("xl/styles.xml", r##"<styleSheet><numFmts><numFmt numFmtId="164" formatCode="yyyy&quot;년&quot; m&quot;월&quot;"/><numFmt numFmtId="165" formatCode="[Red]#,##0.0_);(#,##0.0)"/></numFmts><cellStyleXfs><xf numFmtId="9"/></cellStyleXfs><cellXfs><xf numFmtId="0"/><xf numFmtId="164"/><xf numFmtId="165"/><xf numFmtId="10"/><xf numFmtId="22"/></cellXfs></styleSheet>"##),
            (
                "xl/worksheets/sheet2.xml",
                r#"<worksheet><sheetData><row r="3"><c r="B3" t="s"><v>0</v></c><c r="C3" t="inlineStr"><is><t>직접 쓴 글</t></is></c></row>
                <row r="4"><c r="B4" t="s"><v>1</v></c><c r="C4" s="1"><v>46083</v></c><c r="D4" s="2"><v>-1234567.25</v></c><c r="E4" s="3"><v>0.125</v></c><c r="F4" s="4"><v>46083.75</v></c><c r="G4" t="b"><v>1</v></c><c r="H4"><v>0.30000000000000004</v></c><c r="I4" t="str"><f>A1</f><v>수식 글</v></c></row></sheetData></worksheet>"#,
            ),
            ("xl/worksheets/sheet1.xml", &format!("<worksheet><sheetData>{rows}</sheetData></worksheet>")),
        ],
    );
    let read = read(&xlsx);
    assert_eq!(read.blocks[0], title("정산 & 확인"));
    assert_eq!(
        read.blocks[1],
        table(&[&["항목", "직접 쓴 글", "", "", "", "", "", ""], &["출장비", "2026-03-02", "-1,234,567.3", "12.50%", "2026-03-02 18:00", "TRUE", "0.3", "수식 글"]])
    );
    // 긴 시트는 앞 300줄만 보여 주고 잘렸다고 표시한다.
    assert_eq!(read.blocks[2], title("메모 (숨긴 시트)"));
    assert!(matches!(&read.blocks[3], Block::Table { rows } if rows.len() == 300 && rows[0] == ["10"]));
    assert!(read.truncated);
    // 본문 검색은 줄 수로 자르지 않는다.
    assert!(content::extract(&xlsx, "xlsx").unwrap().ends_with("399"));
    // 공백만 든 줄은 줄 수에 넣지 않아, 그 뒤의 글도 읽는다.
    let blank: String = (2..400).map(|n| format!(r#"<row r="{n}"><c r="A{n}" t="inlineStr"><is><t xml:space="preserve"> </t></is></c></row>"#)).collect();
    let line = |n: usize, text: &str| format!(r#"<row r="{n}"><c r="A{n}" t="inlineStr"><is><t>{text}</t></is></c></row>"#);
    let spaced = zipped(dir.path(), "빈 줄.xlsx", &[("xl/worksheets/sheet1.xml", &format!("<worksheet><sheetData>{}{blank}{}</sheetData></worksheet>", line(1, "처음"), line(400, "마지막")))]);
    let spaced = self::read(&spaced);
    assert_eq!((spaced.blocks, spaced.truncated), (vec![title("시트 1"), table(&[&["처음"], &[""], &["마지막"]])], false));
}

#[test]
fn shows_numbers_like_excel() {
    let shown = |value: f64, code: &str| document::show_number(value, document::number_format(164, Some(code)), false);
    assert_eq!(shown(1234567.0, "#,##0"), "1,234,567");
    assert_eq!(shown(1234567.0, "_-* #,##0_-;-* #,##0_-;_-* \"-\"_-"), "1,234,567");
    // 천원·백만원 단위로 줄여 보이는 정산표
    assert_eq!(shown(1234567.0, "#,##0,"), "1,235");
    assert_eq!(shown(1234567890.0, "#,##0.0,,\"백만원\""), "1,234.6");
    assert_eq!(shown(1.005, "0.00"), "1.01");
    assert_eq!(shown(-2.5, "0"), "-3");
    assert_eq!(shown(0.0825, "0.0%"), "8.3%");
    assert_eq!(shown(1.25, "[h]:mm"), "30:00");
    assert_eq!(shown(0.75, "AM/PM h:mm"), "18:00");
    assert_eq!(shown(46083.0, "m\"월\" d\"일\""), "2026-03-02");
    assert_eq!(shown(1234.5, "General"), "1234.5");
    assert_eq!(document::show_number(44621.0, document::number_format(14, None), true), "2026-03-02");
}

#[test]
fn reads_numbered_parts_when_the_order_is_missing() {
    let dir = tempfile::tempdir().unwrap();
    let slide = |text: &str| format!("<p:sld><a:p><a:r><a:t>{text}</a:t></a:r></a:p></p:sld>");
    let ppt = zipped(dir.path(), "순서 없음.pptx", &[("ppt/slides/slide10.xml", &slide("열째 장")), ("ppt/slides/slide2.xml", &slide("둘째 장"))]);
    assert_eq!(read(&ppt).blocks, [title("슬라이드 1"), text("둘째 장"), title("슬라이드 2"), text("열째 장")]);
    let sheet = r#"<worksheet><sheetData><row r="1"><c r="A1" t="inlineStr"><is><t>남은 값</t></is></c></row></sheetData></worksheet>"#;
    let book = zipped(dir.path(), "순서 없음.xlsx", &[("xl/worksheets/sheet1.xml", sheet)]);
    assert_eq!(read(&book).blocks, [title("시트 1"), text("남은 값")]);
}

#[test]
fn reads_slides_in_presentation_order() {
    let dir = tempfile::tempdir().unwrap();
    let slide = |text: &str| format!("<p:sld><a:p><a:r><a:t>{text}</a:t></a:r></a:p></p:sld>");
    let pptx = zipped(
        dir.path(),
        "발표.pptx",
        &[
            ("ppt/presentation.xml", r#"<p:presentation><p:sldIdLst><p:sldId id="257" r:id="rId8"/><p:sldId id="256" r:id="rId7"/></p:sldIdLst></p:presentation>"#),
            ("ppt/_rels/presentation.xml.rels", r#"<Relationships><Relationship Id="rId7" Target="slides/slide1.xml"/><Relationship Id="rId8" Target="slides/slide2.xml"/></Relationships>"#),
            ("ppt/slides/slide1.xml", &slide("둘째로 옮긴 장")),
            ("ppt/slides/slide2.xml", &slide("첫 장")),
        ],
    );
    assert_eq!(read(&pptx).blocks, [title("슬라이드 1"), text("첫 장"), title("슬라이드 2"), text("둘째로 옮긴 장")]);
}

#[test]
fn reads_tables_on_slides() {
    let dir = tempfile::tempdir().unwrap();
    let words = |text: &str| format!("<a:txBody><a:bodyPr/><a:lstStyle/><a:p><a:r><a:rPr lang=\"ko-KR\"/><a:t>{text}</a:t></a:r></a:p></a:txBody><a:tcPr/>");
    let blank = "<a:txBody><a:bodyPr/><a:p><a:endParaRPr/></a:p></a:txBody><a:tcPr/>";
    // 합친 칸은 첫 칸에 합친 수를 적고 나머지 칸도 비워서 적어 둔다.
    let slide = format!(
        "<p:sld><p:sp><p:txBody><a:p><a:r><a:t>예산 현황</a:t></a:r></a:p></p:txBody></p:sp><p:graphicFrame><a:graphic><a:graphicData><a:tbl><a:tblPr/><a:tblGrid><a:gridCol w=\"9\"/><a:gridCol w=\"9\"/><a:gridCol w=\"9\"/></a:tblGrid><a:tr h=\"9\"><a:tc gridSpan=\"2\">{}</a:tc><a:tc hMerge=\"1\">{blank}</a:tc><a:tc>{}</a:tc></a:tr><a:tr h=\"9\"><a:tc>{}</a:tc><a:tc>{}</a:tc><a:tc>{}</a:tc></a:tr></a:tbl></a:graphicData></a:graphic></p:graphicFrame></p:sld>",
        words("구분"),
        words("금액"),
        words("설비"),
        words("점검 &amp; 보수"),
        words("1,200")
    );
    let pptx = zipped(dir.path(), "예산.pptx", &[("ppt/slides/slide1.xml", &slide)]);
    assert_eq!(read(&pptx).blocks, [title("슬라이드 1"), text("예산 현황"), table(&[&["구분", "", "금액"], &["설비", "점검 & 보수", "1,200"]])]);
}

#[test]
fn reads_exported_tables_and_plain_text() {
    let dir = tempfile::tempdir().unwrap();
    // 사내 시스템이 .xls 이름으로 내려 주는 HTML 표
    let html = "<html><head><style>td{color:red}</style></head><body><table border=1><tr><th>사번</th><th colspan=2>이름</th></tr><tr><td>101</td><td>홍길동</td><td>과장<br>팀장</td></tr></table></body></html>";
    assert_eq!(read_bytes(dir.path(), "명단.xls", html.as_bytes()).blocks, [table(&[&["사번", "이름", ""], &["101", "홍길동", "과장\n팀장"]])]);
    // 엑셀 2003 XML: 빈 줄과 빈 칸은 빼고 다음 번호를 적는다. 만든 사람 같은 문서 정보는 본문이 아니다.
    let xml = r#"<?xml version="1.0"?><?mso-application progid="Excel.Sheet"?><Workbook xmlns:ss="urn:schemas-microsoft-com:office:spreadsheet"><DocumentProperties><Author>작성자</Author></DocumentProperties><Styles><Style ss:ID="s1"><Font ss:Bold="1"/></Style></Styles>
      <Worksheet ss:Name="정산 &amp; 결산"><Table><Column ss:Width="50"/><Row><Cell ss:MergeAcross="1"><Data ss:Type="String">출장비</Data></Cell><Cell><Data ss:Type="Number">1234567</Data></Cell></Row><Row/>
      <Row ss:Index="4"><Cell ss:Index="3"><Data ss:Type="String">위약금</Data></Cell></Row></Table><WorksheetOptions><Zoom>90</Zoom></WorksheetOptions></Worksheet></Workbook>"#;
    let title = Block::Title { text: "정산 & 결산".into() };
    assert_eq!(read_bytes(dir.path(), "정산.xls", xml.as_bytes()).blocks, [title, table(&[&["출장비", "", "1234567"], &["", "", ""], &["", "", "위약금"]])]);
    assert_eq!(read_bytes(dir.path(), "탭.xls", "항목\t값\n가\t1\n".as_bytes()).blocks, [table(&[&["항목", "값"], &["가", "1"]])]);
    assert_eq!(read_bytes(dir.path(), "표.csv", "이름,\"메모, 둘\"\r\n가,\"줄\n바꿈 \"\"인용\"\"\"\r\n".as_bytes()).blocks, [table(&[&["이름", "메모, 둘"], &["가", "줄\n바꿈 \"인용\""]])]);
    // 완성형(CP949) 글자 파일도 깨지지 않는다.
    if cfg!(any(windows, target_os = "macos")) {
        assert_eq!(read_bytes(dir.path(), "메모.txt", &[0xb0, 0xe8, 0xbe, 0xe0, 0x0a, 0x0a, 0xc7, 0xd8, 0xc1, 0xf6]).blocks, [text("계약\n\n해지")]);
    }
    let long = read_bytes(dir.path(), "긴 글.txt", "가나다라마바사\n".repeat(20_000).as_bytes());
    assert!(long.truncated && matches!(&long.blocks[0], Block::Text { text } if text.len() <= 256 * 1024));
}

#[test]
fn reads_rich_text_and_unknown_text_files() {
    let dir = tempfile::tempdir().unwrap();
    let rtf = br"{\rtf1\ansi\ansicpg949{\fonttbl{\f0 Gulim;}}{\*\generator Msftedit;}\f0 No. {\b ABC-123}\par \u44228?\u50557? \{\'31\}\tab end\par}";
    let read = read_bytes(dir.path(), "양식.rtf", rtf);
    assert_eq!(read.blocks, [text("No. ABC-123\n계약 {1}\tend")]);
    // 맥에서 저장한 글은 문단 끝을 역슬래시와 줄바꿈으로 적는다.
    let mac = b"{\\rtf1\\ansi\\ansicpg949\\cocoartf2822\n\\f0\\fs24 \\cf0 \\uc0\\u44228 \\u50557 \\\n\\\nNo. 7\\\r\n\\u54644 \\u51648 }";
    assert_eq!(read_bytes(dir.path(), "맥 메모.rtf", mac).blocks, [text("계약\n\nNo. 7\n해지")]);
    if cfg!(any(windows, target_os = "macos")) {
        // 사내 양식은 .doc 이름의 RTF에 완성형 한글이 든 경우가 많다.
        assert_eq!(read_bytes(dir.path(), "양식.doc", br"{\rtf1\ansi \'b0\'e8\'be\'e0 \'c7\'d8\'c1\'f6\par}").blocks, [text("계약 해지")]);
    }
    // 처음 보는 확장자라도 글자 파일이면 보여 준다.
    assert_eq!(read_bytes(dir.path(), "해석 입력.inp", b"* node\n1, 0.0, 0.0\n").blocks, [text("* node\n1, 0.0, 0.0\n")]);
}

#[test]
fn lists_zip_files_with_old_korean_names() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("자료.zip");
    let mut writer = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
    let stamp = zip::write::SimpleFileOptions::default().last_modified_time(zip::DateTime::from_date_and_time(2026, 3, 2, 9, 30, 0).unwrap());
    writer.start_file("AAAA/BBBB.txt", stamp).unwrap();
    writer.write_all(&[b'x'; 1500]).unwrap();
    writer.finish().unwrap();
    // 이름을 "계약/해지.txt"의 완성형 바이트로 바꿔 옛 프로그램이 만든 압축처럼 만든다.
    let mut data = std::fs::read(&path).unwrap();
    let old = b"AAAA/BBBB.txt";
    let korean = b"\xb0\xe8\xbe\xe0/\xc7\xd8\xc1\xf6.txt";
    let places: Vec<usize> = (0..data.len() - old.len()).filter(|at| &data[*at..*at + old.len()] == old).collect();
    assert_eq!(places.len(), 2);
    for at in places {
        data[at..at + old.len()].copy_from_slice(korean);
    }
    std::fs::write(&path, data).unwrap();
    if cfg!(any(windows, target_os = "macos")) {
        assert_eq!(read(&path).blocks, [title("압축 파일 안의 항목 1개"), table(&[&["이름", "크기", "수정한 날짜"], &["계약/해지.txt", "2KB", "2026-03-02 09:30"]])]);
        // 풀었을 때도 이름이 깨지지 않는다.
        let engine = every_directory_lib::store::Engine::new(dir.path().join("data")).unwrap();
        let root = dir.path().join("업무");
        std::fs::create_dir(&root).unwrap();
        std::fs::rename(&path, root.join("자료.zip")).unwrap();
        let id = engine.scan(&json!({"absolutePath":root.canonicalize().unwrap()})).unwrap().id;
        let request = json!({"action":"unzip","entries":[{"rootId":id,"path":"자료.zip"}],"destination":{"rootId":id,"path":""},"name":"풀기"});
        every_directory_lib::dispatch(&engine, "operation", request).unwrap();
        assert_eq!(std::fs::read(root.join("풀기/계약/해지.txt")).unwrap().len(), 1500);
    }
}

#[test]
fn finds_who_is_editing() {
    let dir = tempfile::tempdir().unwrap();
    // 오피스가 남기는 파일: 옛 글자표 이름(54·55바이트) 뒤에 유니코드 이름이 한 번 더 있다.
    let owner = |start: usize, name: &str| {
        let mut data = vec![0u8; start];
        data[0] = 3;
        data[1..4].copy_from_slice(b"???");
        data.extend((name.encode_utf16().count() as u16).to_le_bytes());
        data.extend(name.encode_utf16().flat_map(u16::to_le_bytes));
        data.resize(start + 110, 0);
        data
    };
    let write = |name: &str, data: &[u8]| std::fs::write(dir.path().join(name), data).unwrap();
    for name in ["분기 실적 보고서.docx", "회의록.docx", "정산.xlsx", "1_정산.xlsx", "신정산.xlsx", "혼자 쓰는 문서.docx", "회의.odt", "지난달 회의 자료.docx", "견적서.hwp"] {
        write(name, b"x");
    }
    write("~$ 실적 보고서.docx", &owner(54, "홍길동"));
    write("~$회의록.docx", &owner(54, "박 사원"));
    write("~$정산.xlsx", &owner(55, "김 과장"));
    write(".~lock.회의.odt#", ",이 대리,PC-1,26.12.2026 09:00,file:///x;".as_bytes());
    // 한 달 전에 비정상 종료로 남은 파일
    write("~$달 회의 자료.docx", &owner(54, "퇴사자"));
    std::fs::File::options().write(true).open(dir.path().join("~$달 회의 자료.docx")).unwrap().set_modified(std::time::SystemTime::now() - std::time::Duration::from_secs(30 * 86400)).unwrap();
    // 윈도우의 오피스와 한글은 문서를 다른 프로그램이 쓰지 못하게 잡아 둔다.
    #[cfg(windows)]
    let held: Vec<_> = {
        use std::os::windows::fs::OpenOptionsExt;
        ["분기 실적 보고서.docx", "회의록.docx", "정산.xlsx", "회의.odt", "견적서.hwp"].map(|name| std::fs::OpenOptions::new().read(true).share_mode(1).open(dir.path().join(name)).unwrap()).into()
    };
    let editor = |name: &str| document::editor(&dir.path().join(name));
    assert_eq!(editor("분기 실적 보고서.docx").as_deref(), Some("홍길동"));
    assert_eq!(editor("회의록.docx").as_deref(), Some("박 사원"));
    assert_eq!(editor("정산.xlsx").as_deref(), Some("김 과장"));
    assert_eq!(editor("회의.odt").as_deref(), Some("이 대리"));
    // 이름의 뒷부분만 같은 문서, 오래전에 남은 표시, 아무도 열지 않은 문서는 편집 중이 아니다.
    for name in ["1_정산.xlsx", "신정산.xlsx", "지난달 회의 자료.docx", "혼자 쓰는 문서.docx"] {
        assert_eq!(editor(name), None, "{name}");
    }
    // 이름을 남기지 않는 한글 문서는 윈도우에서 어느 프로그램이 열었는지 알려 준다.
    let program = editor("견적서.hwp");
    assert_eq!(program.is_some(), cfg!(windows), "{program:?}");
    assert!(program.is_none_or(|text| text.starts_with("이 PC의 ") && text.len() > "이 PC의 ".len()));
    #[cfg(windows)]
    drop(held);
    // 워드는 앞 두 글자만 다른 문서끼리 표시를 구별할 수 없다. 잠금을 확인할 수 있는 윈도우는 그 문서만 알린다.
    write("반기 실적 보고서.docx", b"x");
    let unsure = editor("분기 실적 보고서.docx");
    assert_eq!(unsure.as_deref(), if cfg!(windows) { None } else { Some("홍길동(이름이 비슷한 다른 문서일 수 있음)") });
}

#[test]
fn crafted_documents_stop_early_and_keep_their_text() {
    let dir = tempfile::tempdir().unwrap();
    // 끝(;)이 없는 글자 참조가 수백만 개여도 저마다 문서 끝까지 찾지 않는다.
    let start = std::time::Instant::now();
    let long = format!("<w:p><w:r><w:t>앞 글{}</w:t></w:r></w:p>", "&".repeat(3_000_000));
    let read_long = read(&zipped(dir.path(), "참조.docx", &[("word/document.xml", &long)]));
    assert!(matches!(&read_long.blocks[..], [Block::Text { text }] if text.starts_with("앞 글&&&")));
    assert!(start.elapsed().as_secs() < 20, "{:?}", start.elapsed());
    // 표가 수없이 겹쳐도 가장 안쪽 칸의 글을 잃지 않는다.
    let deep = ["<w:tbl><w:tr><w:tc>".repeat(200), "<w:p><w:r><w:t>안쪽 글</w:t></w:r></w:p>".into(), "</w:tc></w:tr></w:tbl>".repeat(200), "<w:p><w:r><w:t>표 뒤의 글</w:t></w:r></w:p>".into()].concat();
    assert_eq!(read(&zipped(dir.path(), "겹친 표.docx", &[("word/document.xml", &deep)])).blocks, [text("안쪽 글\n표 뒤의 글")]);
}

// 문서를 읽다가 예상하지 못한 오류가 나도 그 문서만 읽지 못한 것으로 한다.
#[test]
fn an_unexpected_error_only_fails_that_document() {
    assert_eq!(document::guarded(|| 1), Ok(1));
    assert!(document::guarded(|| -> i32 { panic!("시험용 오류") }).unwrap_err().contains("손상되었거나"));
}

#[test]
fn never_panics_on_damaged_documents() {
    let dir = tempfile::tempdir().unwrap();
    let mut seed = 0x2545_f491u32;
    let mut random = move |limit: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed as usize % limit
    };
    let docx = std::fs::read(zipped(dir.path(), "원본.docx", &[("word/document.xml", "<w:p><w:tbl><w:tr><w:tc><w:t>가</w:t></w:tc></w:tr></w:tbl></w:p>")])).unwrap();
    for (name, data) in [("a.hwp", sample("report.hwp")), ("a.doc", sample("contract.doc")), ("a.xls", sample("settlement.xls")), ("a.docx", docx)] {
        for round in 0..400 {
            let mut broken = data.clone();
            for _ in 0..=round % 12 {
                let at = random(broken.len());
                broken[at] = random(256) as u8;
            }
            if round % 5 == 0 {
                broken.truncate(random(data.len()).max(8));
            }
            read_bytes(dir.path(), name, &broken);
        }
    }
    // 파워포인트는 슬라이드가 든 앞부분만 망가뜨린다. 파일이 커서 횟수를 줄인다.
    let ppt = sample("slides.ppt.gz");
    for _ in 0..60 {
        let mut broken = ppt.clone();
        for _ in 0..20 {
            let at = random(broken.len());
            broken[at] = random(256) as u8;
        }
        read_bytes(dir.path(), "a.ppt", &broken);
        let noise: Vec<u8> = (0..400).map(|_| [b'{', b'}', b'\\', b'\'', b'u', b'1', b'-', b' ', b'*', 0xb0][random(10)]).collect();
        read_bytes(dir.path(), "a.doc", &[&b"{\\rtf"[..], &noise].concat());
    }
}
