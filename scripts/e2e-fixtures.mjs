import {execFileSync} from "node:child_process";
import { createWriteStream } from "node:fs";
import { chmod, copyFile, mkdir, readFile, utimes, writeFile } from "node:fs/promises";
import path from "node:path";
import { pipeline } from "node:stream/promises";
import { gunzipSync } from "node:zlib";
import sharp from "sharp";
import yazl from "yazl";

// 압축 안에 XML을 넣은 문서(docx·xlsx·pptx·hwpx)를 만든다.
async function officeFile(file, entries) {
  const zip = new yazl.ZipFile();
  for (const [name, text] of entries) zip.addBuffer(Buffer.from(text), name);
  zip.end();
  await pipeline(zip.outputStream, createWriteStream(file));
}

// 한글 본문(계약 해지 조건)을 2바이트 글꼴 + ToUnicode 표로 담은 PDF
function koreanPdf() {
  const codes = { "계": "ACC4", "약": "C57D", " ": "0020", "해": "D574", "지": "C9C0", "조": "C870", "건": "AC74" };
  const keys = Object.keys(codes);
  const text = "계약 해지 조건";
  const hex = [...text].map((c) => (keys.indexOf(c) + 1).toString(16).padStart(4, "0")).join("");
  const cmap = `/CIDInit /ProcSet findresource begin 12 dict begin begincmap\n1 begincodespacerange <0000> <FFFF> endcodespacerange\n${keys.length} beginbfchar\n${keys.map((c, i) => `<${(i + 1).toString(16).padStart(4, "0")}> <${codes[c]}>`).join("\n")}\nendbfchar\nendcmap`;
  const content = `BT /F1 12 Tf 72 700 Td <${hex}> Tj ET`;
  const objects = [
    "<< /Type /Catalog /Pages 2 0 R >>",
    "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
    "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 600 800] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> >>",
    `<< /Length ${Buffer.byteLength(content)} >>\nstream\n${content}\nendstream`,
    "<< /Type /Font /Subtype /Type0 /BaseFont /Korean /Encoding /Identity-H /ToUnicode 6 0 R >>",
    `<< /Length ${Buffer.byteLength(cmap)} >>\nstream\n${cmap}\nendstream`,
  ];
  let result = "%PDF-1.4\n";
  objects.forEach((object, index) => {
    result += `${index + 1} 0 obj\n${object}\nendobj\n`;
  });
  return result + "trailer\n<< /Root 1 0 R >>\n%%EOF\n";
}

// 본문 검색 검증 문서: 이름에는 없고 본문에만 ‘계약 해지’가 있다.
async function contentFixtures(folder) {
  await mkdir(folder, { recursive: true });
  await officeFile(path.join(folder, "초안 문서.docx"), [["word/document.xml", "<w:document><w:body><w:p><w:r><w:t>계약 </w:t></w:r><w:r><w:t>해지 조건을 정리합니다</w:t></w:r></w:p></w:body></w:document>"]]);
  await officeFile(path.join(folder, "정산 표.xlsx"), [["xl/sharedStrings.xml", "<sst><si><t>계약 해지 위약금</t></si></sst>"], ["xl/worksheets/sheet1.xml", '<worksheet><sheetData><row r="1"><c r="A1" t="s"><v>0</v></c></row></sheetData></worksheet>']]);
  await officeFile(path.join(folder, "발표 자료.pptx"), [["ppt/slides/slide1.xml", "<p:sld><a:p><a:r><a:t>계약 해지 일정</a:t></a:r></a:p></p:sld>"]]);
  await officeFile(path.join(folder, "검토 의견.hwpx"), [["Contents/section0.xml", "<hs:sec><hp:p><hp:run><hp:t>계약 해지 검토</hp:t></hp:run></hp:p></hs:sec>"]]);
  await writeFile(path.join(folder, "스캔 본.pdf"), koreanPdf());
  // 옛 이진 형식(hwp·doc·xls·ppt)은 저장소의 시험 문서를 쓴다. 모두 본문에 ‘계약 해지’가 있다.
  const samples = path.resolve("src-tauri/tests/documents");
  await copyFile(path.join(samples, "report.hwp"), path.join(folder, "설계 의견.hwp"));
  await copyFile(path.join(samples, "contract.doc"), path.join(folder, "용역 문서.doc"));
  await copyFile(path.join(samples, "settlement.xls"), path.join(folder, "옛 정산.xls"));
  await writeFile(path.join(folder, "옛 발표.ppt"), gunzipSync(await readFile(path.join(samples, "slides.ppt.gz"))));
  // CP949(EUC-KR)로 저장한 메모: 계약 해지
  await writeFile(path.join(folder, "옛날 메모.txt"), Buffer.from([0xb0, 0xe8, 0xbe, 0xe0, 0x20, 0xc7, 0xd8, 0xc1, 0xf6]));
}

// 시트가 두 개인 예산 문서
const budget = (file) => officeFile(file, [
  ["xl/workbook.xml", '<workbook><sheets><sheet name="집행" r:id="rId1"/><sheet name="계획" r:id="rId2"/></sheets></workbook>'],
  ["xl/_rels/workbook.xml.rels", '<Relationships><Relationship Id="rId1" Target="worksheets/sheet1.xml"/><Relationship Id="rId2" Target="worksheets/sheet2.xml"/></Relationships>'],
  ["xl/worksheets/sheet1.xml", '<worksheet><sheetData><row r="1"><c r="A1" t="inlineStr"><is><t>항목</t></is></c><c r="B1" t="inlineStr"><is><t>금액</t></is></c></row><row r="2"><c r="A2" t="inlineStr"><is><t>출장비</t></is></c><c r="B2"><v>125000</v></c></row></sheetData></worksheet>'],
  ["xl/worksheets/sheet2.xml", '<worksheet><sheetData><row r="1"><c r="A1" t="inlineStr"><is><t>다음 분기 계획</t></is></c></row></sheetData></worksheet>'],
]);

// 미리보기 검증 문서: 한글·옛 오피스는 저장소의 시험 문서를 쓰고, 나머지는 여기서 만든다.
async function documentFixtures(folder) {
  await mkdir(folder, { recursive: true });
  const samples = path.resolve("src-tauri/tests/documents");
  const hangul = await readFile(path.join(samples, "report.hwp"));
  await writeFile(path.join(folder, "설계 보고서.hwp"), hangul);
  await copyFile(path.join(samples, "contract.doc"), path.join(folder, "용역 계약.doc"));
  await copyFile(path.join(samples, "settlement.xls"), path.join(folder, "정산 내역.xls"));
  await writeFile(path.join(folder, "분기 발표.ppt"), gunzipSync(await readFile(path.join(samples, "slides.ppt.gz"))));
  await officeFile(path.join(folder, "회의록.docx"), [["word/document.xml", "<w:document><w:body><w:p><w:r><w:t>주간 회의록</w:t></w:r></w:p><w:tbl><w:tr><w:tc><w:p><w:r><w:t>담당</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>기한</w:t></w:r></w:p></w:tc></w:tr><w:tr><w:tc><w:p><w:r><w:t>배관팀</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>3월 15일</w:t></w:r></w:p></w:tc></w:tr></w:tbl></w:body></w:document>"]]);
  await budget(path.join(folder, "예산.xlsx"));
  await officeFile(path.join(folder, "발표 초안.pptx"), [["ppt/slides/slide1.xml", "<p:sld><a:p><a:r><a:t>첫 장 제목</a:t></a:r></a:p></p:sld>"], ["ppt/slides/slide2.xml", "<p:sld><a:p><a:r><a:t>둘째 장 내용</a:t></a:r></a:p></p:sld>"]]);
  const firstPage = await sharp({ create: { width: 180, height: 254, channels: 3, background: "#f4f6fb" } }).png().toBuffer();
  await officeFile(path.join(folder, "검토서.hwpx"), [["Contents/section0.xml", "<hs:sec><hp:p><hp:run><hp:t>한글 새 형식 검토서</hp:t></hp:run></hp:p></hs:sec>"], ["Preview/PrvImage.png", firstPage]]);
  await officeFile(path.join(folder, "자료 묶음.zip"), [["도면/배관도.dwg", "x"], ["읽어 보세요.txt", "안내"]]);
  await writeFile(path.join(folder, "안내.pdf"), pdf());
  // 암호를 건 한글 문서: 머리글의 암호 표시(2)를 켠다.
  const locked = Buffer.from(hangul);
  locked[locked.indexOf("HWP Document File") + 36] |= 2;
  await writeFile(path.join(folder, "암호 문서.hwp"), locked);
  // 문서 보안 프로그램이 감싼 파일: 원래 형식의 표시가 사라진다.
  await writeFile(path.join(folder, "보안 문서.docx"), Buffer.concat([Buffer.from("SECURED\0\x01\x02"), Buffer.from(Array.from({ length: 4000 }, (_, n) => (n * 31) % 251))]));
  // 다른 사람이 열어 둔 문서: 워드가 만드는 ~$ 파일(1바이트 길이 + 이름, 54바이트부터 유니코드 이름). 짧은 이름은 앞에 ~$만 붙는다.
  await officeFile(path.join(folder, "공동 작업.docx"), [["word/document.xml", "<w:document><w:body><w:p><w:r><w:t>공동 작업 문서</w:t></w:r></w:p></w:body></w:document>"]]);
  const owner = Buffer.alloc(162);
  const name = "김예시";
  owner.writeUInt16LE(name.length, 54);
  owner.write(name, 56, "utf16le");
  await writeFile(path.join(folder, "~$공동 작업.docx"), owner);
}

// PDF 렌더러 검증용 최소 3페이지 문서. 각 객체의 실제 바이트 위치로 xref를 만든다.
function pdf() {
  const objects = [
    "<< /Type /Catalog /Pages 2 0 R >>",
    "<< /Type /Pages /Kids [3 0 R 5 0 R 7 0 R] /Count 3 >>",
  ];
  for (let i = 0; i < 3; i++) {
    objects.push(
      `<< /Type /Page /Parent 2 0 R /MediaBox [0 0 600 800] /Contents ${4 + i * 2} 0 R /Resources << /Font << /F1 9 0 R >> >> >>`,
    );
    const content = `BT /F1 18 Tf 60 700 Td (E2E page ${i + 1}) Tj ET`;
    objects.push(
      `<< /Length ${Buffer.byteLength(content)} >>\nstream\n${content}\nendstream`,
    );
  }
  objects.push("<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>");
  let result = "%PDF-1.4\n";
  const offsets = [];
  objects.forEach((object, index) => {
    offsets.push(Buffer.byteLength(result));
    result += `${index + 1} 0 obj\n${object}\nendobj\n`;
  });
  const xref = Buffer.byteLength(result);
  result +=
    `xref\n0 ${objects.length + 1}\n0000000000 65535 f \n` +
    offsets
      .map((offset) => `${String(offset).padStart(10, "0")} 00000 n \n`)
      .join("");
  result += `trailer\n<< /Root 1 0 R /Size ${objects.length + 1} >>\nstartxref\n${xref}\n%%EOF\n`;
  return result;
}
// 첫 실행 추천 폴더 검증용 폴더 두 개를 만들고 경로를 돌려준다.
export async function suggestedFolders(base) {
  const folders = [path.join(base, "추천 문서"), path.join(base, "추천 다운로드")];
  for (const [index, folder] of folders.entries()) {
    await mkdir(folder, { recursive: true });
    await writeFile(path.join(folder, `추천 파일 ${index + 1}.txt`), "suggested");
  }
  return folders;
}
// 부서 기본 설정 검증용 내용: 공유 폴더와 지금 열 수 없는 폴더, 화면·검색 설정, 저장한 검색과 즐겨찾기
export function companyDefaults(root) {
  return {
    app: "every-directory",
    format: 1,
    folders: [root, path.join(path.dirname(root), "꺼진 서버")],
    preferences: { fontScale: 120 },
    desktop: { defaultSearchMode: "normal" },
    screen: { theme: "dark", density: "compact" },
    savedSearches: [{ name: "보고 문서", query: "보고서", mode: "normal", category: "all", folder: path.join(root, "보고") }],
    favorites: [path.join(root, "양식")],
  };
}
export async function prepare(root, suite) {
  await mkdir(root, { recursive: true });
  if (suite === "company") {
    for (const folder of ["보고", "양식"]) await mkdir(path.join(root, folder));
    for (const name of ["공지.txt", "보고/2026 보고서.txt", "양식/신청서.txt", "양식/보고서 양식.txt"]) await writeFile(path.join(root, name), `부서 자료 ${name}`);
    return;
  }
  if(suite==="history"){
    for(const folder of ["대상","$Recycle.Bin/a",".hidden","문서/경로 보고서"])await mkdir(path.join(root,folder),{recursive:true});
    for(const name of ["업무 보고서.txt","$budget.txt","~$lock.docx","cache.tmp","native-hidden.txt","$Recycle.Bin/a/deleted.txt",".hidden/secret.txt","문서/경로 보고서/보관.txt"])await writeFile(path.join(root,name),"history fixture");
    // 운영체제 숨김 표시: Windows는 숨김 속성, macOS는 Finder 숨김 플래그
    if(process.platform==="win32")execFileSync("attrib.exe",["+H",path.join(root,"native-hidden.txt")],{windowsHide:true});
    else execFileSync("chflags",["hidden",path.join(root,"native-hidden.txt")]);
    return;
  }
  if(suite==="ux"){
    for(const folder of ["가 폴더/하위","나 폴더"])await mkdir(path.join(root,folder),{recursive:true});
    for(const name of ["가 폴더/하위/내용.txt","다 문서.txt","사 삭제용.txt","아 이름변경.txt","자 마지막.txt"])await writeFile(path.join(root,name),`ux ${name}`);
    await writeFile(path.join(root,"라 계산.xlsx"),"xlsx placeholder");
    await writeFile(path.join(root,"마 보고서.pdf"),pdf());
    await sharp({create:{width:96,height:64,channels:3,background:"#2f7fd8"}}).png().toFile(path.join(root,"바 그림.png"));
    return;
  }
  if(suite==="explorer"){
    for(const folder of ["문서/하위","비공개/하위","대상"])await mkdir(path.join(root,folder),{recursive:true});
    await writeFile(path.join(root,"업무 보고서.txt"),"미리보기 검증\n".repeat(60));
    await writeFile(path.join(root,"문서/하위/보관.txt"),"자료");
    await writeFile(path.join(root,"비공개/하위/제외 검증.txt"),"검색 제외 · 탐색 유지");
    await writeFile(path.join(root,"안내.pdf"),pdf());
    // 정렬 검증: 영문·숫자 이름(자연 순서 2 < 10, 영문이 한글보다 앞)
    await writeFile(path.join(root,"Notes 2.txt"),"정렬");
    await writeFile(path.join(root,"Notes 10.txt"),"정렬");
    await sharp({create:{width:320,height:180,channels:3,background:"#6389c6"}}).png().toFile(path.join(root,"이미지.png"));
    // 색인하지 않은 위치(이 PC)의 탐색·작업 검증용. 연결 폴더 바깥(같은 임시 폴더)에 둔다.
    await mkdir(path.join(path.dirname(root),"색인 밖 폴더","하위"),{recursive:true});
    await writeFile(path.join(path.dirname(root),"색인 밖 폴더","바깥 파일.txt"),"색인 밖 원본");
    return;
  }
  if (suite === "documents") {
    await documentFixtures(path.join(root, "문서"));
    return;
  }
  if (suite === "find") {
    // days일 전에 수정한 파일을 만든다.
    const write = async (name, days, text = name) => {
      const file = path.join(root, name);
      await mkdir(path.dirname(file), { recursive: true });
      if (name.endsWith(".docx")) await officeFile(file, [["word/document.xml", `<w:document><w:body><w:p><w:r><w:t>${text}</w:t></w:r></w:p></w:body></w:document>`]]);
      else await writeFile(file, text);
      const when = new Date(Date.now() - days * 86_400_000);
      await utimes(file, when, when);
    };
    await write("계약.txt", 40);
    await write("계약 검토.txt", 3);
    await write("계약 변경.txt", 20);
    await write("회의 계약 목록.txt", 0);
    await write("업무/2026/계약/용역 계약서.hwp", 0);
    await write("업무/2026/계약/변경/변경 계약서.txt", 0);
    await write("업무/2025/계약/지난 계약서.txt", 400);
    await write("도면/ABC-123-MD_045 개정2.dwg", 19);
    await write("도면/ABC-129-MD-045.dwg", 21);
    await write("사진/현장.png", 0);
    await write("본문/위약 안내.docx", 10, `${"용역 수행 일반 조건을 설명한다. ".repeat(20)}제12조 위약금은 계약 금액의 10%로 한다. ${"붙임 자료를 참고한다. ".repeat(20)}`);
    await write("본문/회의 메모.docx", 11, "다음 회의는 월요일에 한다.");
    // 색인하지 않은 위치(이 PC). 연결 폴더 바깥(같은 임시 폴더)에 둔다.
    const outside = path.join(path.dirname(root), "색인 밖 폴더", "하위");
    await mkdir(outside, { recursive: true });
    await writeFile(path.join(outside, "바깥 보고서.txt"), "바깥");
    return;
  }
  if (suite === "work") {
    // 며칠 전에 고친 파일로 만들어 최신순을 확인할 수 있게 한다.
    const write = async (name, days, text = name) => {
      const file = path.join(root, name);
      await mkdir(path.dirname(file), { recursive: true });
      await writeFile(file, text);
      const at = new Date(Date.now() - days * 86_400_000);
      await utimes(file, at, at);
    };
    await write("업무/계약/용역 계약서_v1.txt", 30, "계약 v1");
    await write("업무/계약/용역 계약서_v2.txt", 10, "계약 v2");
    await write("업무/계약/주간보고_2026-03-02.txt", 9);
    await write("업무/보고/용역 계약서_진짜최종.txt", 2, "계약 최종");
    await write("업무/보고/용역 계약서_홍길동.txt", 1, "다른 사람 계약");
    await write("업무/보고/운영계획_2026-03-02.txt", 8);
    await write("업무/보고/운영계획_2026-04-06.txt", 4);
    await write("도면/배관도.txt", 5);
    await write("모을 곳/안내.txt", 3);
    await write("새 과제/안내.txt", 3);
    for (const number of [1, 2, 3]) await write(`사진/IMG_0${number}.jpg`, number, "x".repeat(number));
    return;
  }
  if (suite === "undo") {
    const write = async (name, text) => { await mkdir(path.dirname(path.join(root, name)), { recursive: true }); await writeFile(path.join(root, name), text); };
    for (const folder of ["옮기기/대상", "충돌/받은 폴더"]) await mkdir(path.join(root, folder), { recursive: true });
    await write("이름/가.txt", "이름");
    for (const number of [1, 2, 3]) await write(`일괄/사진 ${number}.txt`, `사진 ${number}`);
    await write("삭제/지울 문서.txt", "지울 내용");
    await write("삭제/남길 문서.txt", "남길 내용");
    await write("옮기기/자료.txt", "자료");
    await write("충돌/받은 폴더/보고서.txt", "예전 내용");
    await write("충돌/받은 폴더/기존.txt", "기존");
    await utimes(path.join(root, "충돌/받은 폴더/보고서.txt"), new Date("2026-01-05"), new Date("2026-01-05"));
    await write("충돌/보고서.txt", "새 내용");
    // macOS에서는 쓰기 금지 폴더를 옮길 수 없다. 두 폴더를 함께 지우면 첫 폴더만 끝나고 멈춘다.
    await write("일부/가 폴더/속.txt", "속");
    await mkdir(path.join(root, "일부/나 잠긴 폴더"));
    await chmod(path.join(root, "일부/나 잠긴 폴더"), 0o555);
    // 두 번에 나누어 이름이 바뀔 파일
    for (const number of [1, 2, 3, 4, 5]) await write(`차례로/나${number}.txt`, `차례 ${number}`);
    // 한꺼번에 다룰 많은 파일
    await write("많은 파일 받을 곳/안내.txt", "안내");
    await mkdir(path.join(root, "많은 파일"));
    await Promise.all(Array.from({ length: 1200 }, (_, index) => writeFile(path.join(root, "많은 파일", `IMG_${String(index + 1).padStart(4, "0")}.txt`), `사진 ${index + 1}`)));
    // 색인하지 않은 위치(이 PC). 여기서 지우면 운영체제 휴지통으로 간다.
    await mkdir(path.join(path.dirname(root), "색인 밖 폴더"), { recursive: true });
    await writeFile(path.join(path.dirname(root), "색인 밖 폴더", "바깥 문서.txt"), "바깥 내용");
    await writeFile(path.join(path.dirname(root), "색인 밖 폴더", "바깥 이웃.txt"), "이웃");
    return;
  }
  if(suite==="audit"){
    await mkdir(path.join(root,"대상"));
    await Promise.all(Array.from({length:1205},(_,n)=>writeFile(path.join(root,`audit_${String(n).padStart(4,"0")}.txt`),"x".repeat(n+1))));
    return;
  }
  if(suite==="tree"){
    for(const folder of ["문서/2026/분기","깊은 폴더/설계 검토/기계 계통/배관 해석/최종 보고서/첨부 자료/도면 원본","문서함/개인","대상/보관",".숨김/내부"])
      await mkdir(path.join(root,folder),{recursive:true});
    await writeFile(path.join(root,"문서/2026/분기/업무 보고서.txt"),"트리 검증용 예시");
  }
  if (suite === "drag") await writeFile(path.join(path.dirname(root), "외부 드롭.txt"), "외부 원본");
  if (suite === "windows") {
    await mkdir(path.join(root, "Reports", "하위"), { recursive: true });
    await writeFile(path.join(root, "Reports", "원본.txt"), "원본");
    await writeFile(path.join(root, "Reports", "a.txt"), "a");
    await writeFile(path.join(root, "Reports", "z.txt"), "z");
    await writeFile(path.join(root, ".hidden.txt"), "hidden");
    return;
  }
  if (suite === "desktop") {
    for (const name of ["문서", "이미지", "정리함"])
      await mkdir(path.join(root, name));
    await writeFile(
      path.join(root, "문서", "업무 보고서 2026.txt"),
      "한글 검색과 미리보기\n".repeat(50),
    );
    await writeFile(path.join(root, "문서", "회의록.md"), "회의록");
    await writeFile(path.join(root, "문서", "개발 계획.pdf"), pdf());
    await sharp({
      create: { width: 320, height: 180, channels: 3, background: "#6389c6" },
    })
      .png()
      .toFile(path.join(root, "이미지", "작업 화면.png"));
  } else {
    await mkdir(path.join(root, "대상"), {recursive:true});
    await mkdir(path.join(root, "문서"), {recursive:true});
    await writeFile(path.join(root, "업무 보고서.txt"), "한글 원본 내용");
    await writeFile(path.join(root, "쏠리마인드.txt"), "된소리 검색");
    await writeFile(path.join(root, "README.md"), "# readme");
    await writeFile(path.join(root, "문서", "메모.txt"), "메모");
    if (suite === "quick") {
      await writeFile(path.join(root, "문서", "YK5 정산표.xlsx"), "xlsx placeholder");
      await writeFile(path.join(root, "문서", "MyBigReport.pdf"), "acronym fixture");
      // 빠른 검색 창 안에서 미리 볼 문서
      await copyFile(path.resolve("src-tauri/tests/documents/report.hwp"), path.join(root, "문서", "현장 설계도.hwp"));
      await budget(path.join(root, "문서", "출장 예산안.xlsx"));
      // 이름이 비슷한 다른 파일. 어제 고친 것으로 해 검색 결과에서 위 파일보다 뒤에 나온다.
      const similar = path.join(root, "문서", "출장 예산안_부산.xlsx");
      await writeFile(similar, "xlsx placeholder");
      await utimes(similar, new Date(Date.now() - 86_400_000), new Date(Date.now() - 86_400_000));
      // 사용자 동작이 셸을 거치지 않는지 확인하는 위험한 이름(Windows에서도 쓸 수 있는 글자만)
      await writeFile(path.join(root, "주입 시험; touch hacked && echo $(id).txt"), "injection fixture");
    }
    // 검색 방식(와일드카드·정규식·퍼지·연산자) 검증용 이름
    if (suite === "search") await contentFixtures(path.join(root, "본문"));
    if (suite === "search")
      for (const name of ["IMG_0042.jpg", "IMG_12.jpg", "회의록_2026-03.docx", "Invoice_2025.PDF", "프로젝트 계획서.hwp", "configuration.json", "업무 계획.txt", "MyBigReport.pdf"])
        await writeFile(path.join(root, "문서", name), "search fixture");
    if (suite === "actions")
      await sharp({
        create: { width: 320, height: 180, channels: 3, background: "#6389c6" },
      })
        .png()
        .toFile(path.join(root, "이미지.png"));
    if (suite === "grid")
      await Promise.all(
        Array.from({ length: 310 }, (_, n) =>
          writeFile(
            path.join(root, `zzgrid_${String(n).padStart(4, "0")}.txt`),
            String(n),
          ),
        ),
      );
  }
}
