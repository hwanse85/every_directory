// 업무 문서 미리보기 E2E: 한글·오피스·PDF·압축 파일을 앱 안에서 열어 글·표·첫 장 그림과 안내 문구를 확인한다.
(async () => {
  const kit = window.edKit("documents");
  const { until, verify, key, find, dialog, go, select, section, pause, request } = kit;
  const body = () => document.querySelector(".preview-modal .preview-body");
  // 스페이스로 미리보기를 열고 내용이 나올 때까지 기다린다.
  async function preview(name, ready) {
    await select(name);
    key(document.activeElement, " ");
    await until(() => body() && !body().querySelector(".spin") && ready(body()), `${name} 미리보기`);
    return body();
  }
  async function close() {
    dialog()?.querySelector('[aria-label="닫기"]')?.click();
    await until(() => !dialog(), "미리보기 닫기");
  }
  await kit.start();
  await go("문서", "설계 보고서.hwp");

  await section("한글 문서", async () => {
    const hangul = await preview("설계 보고서.hwp", (view) => view.textContent.includes("설계 검토 보고서"));
    await kit.shot("hwp");
    verify("hwp는 글과 표를 앱 안에서 표시", hangul.querySelector("table")?.textContent.includes("배관") && hangul.textContent.includes("계약 해지 조건"));
    const page = hangul.querySelector(".document-page img");
    await until(() => page.complete && page.naturalWidth > 0, "첫 장 그림");
    const small = page.getBoundingClientRect().width;
    hangul.querySelector(".document-page").click();
    await until(() => page.getBoundingClientRect().width > small, "첫 장 크게 보기");
    verify("hwp 첫 장 그림을 보여 주고 누르면 커짐", hangul.querySelector(".document-page").getAttribute("aria-pressed") === "true");
    verify("미리보기에서 기본 앱으로 열기·사본 저장 제공", ["기본 앱으로 열기", "사본 저장"].every((text) => kit.button(text)));
    await close();
    const modern = await preview("검토서.hwpx", (view) => view.textContent.includes("한글 새 형식 검토서"));
    const cover = modern.querySelector(".document-page img");
    await until(() => cover?.complete && cover.naturalWidth === 180, "hwpx 첫 장 그림");
    verify("hwpx도 글과 첫 장 그림 표시", cover.getBoundingClientRect().height > 100);
    await close();
  });

  await section("오피스 문서", async () => {
    const word = await preview("회의록.docx", (view) => view.textContent.includes("주간 회의록"));
    verify("docx 글과 표 표시", [...word.querySelectorAll("td")].some((cell) => cell.textContent === "배관팀"));
    await close();
    const sheet = await preview("예산.xlsx", (view) => view.querySelector("table"));
    await kit.shot("xlsx");
    verify("xlsx 시트별 표와 숫자 오른쪽 맞춤", [...sheet.querySelectorAll("td.number")].some((cell) => cell.textContent === "125000" && getComputedStyle(cell).textAlign === "right"));
    verify("시트가 여럿이면 이름 단추로 이동", [...sheet.querySelectorAll(".document-jumps button")].map((item) => item.textContent).join() === "집행,계획");
    await close();
    const slides = await preview("발표 초안.pptx", (view) => view.textContent.includes("첫 장 제목"));
    await kit.shot("pptx");
    verify("pptx 슬라이드 글을 순서대로 표시", slides.textContent.indexOf("첫 장 제목") < slides.textContent.indexOf("둘째 장 내용"));
    await close();
    for (const [name, text] of [["용역 계약.doc", "위약금"], ["정산 내역.xls", "1,234,567"], ["분기 발표.ppt", "분기 실적 보고"]]) {
      await preview(name, (view) => view.textContent.includes(text));
      await close();
    }
    verify("옛 형식 doc·xls·ppt도 글과 표 표시", true);
  });

  await section("PDF와 압축 파일", async () => {
    await preview("안내.pdf", (view) => view.querySelector("canvas"));
    await close();
    const zip = await preview("자료 묶음.zip", (view) => view.textContent.includes("배관도.dwg"));
    verify("압축을 풀지 않고 ZIP 안의 파일 목록 표시", zip.textContent.includes("읽어 보세요.txt"));
    await close();
  });

  await section("읽지 못하는 이유", async () => {
    const locked = await preview("암호 문서.hwp", (view) => view.querySelector(".document-status.locked"));
    await kit.shot("locked");
    verify("암호가 걸린 문서는 이유를 안내", locked.textContent.includes("암호가 걸린"));
    await close();
    const secured = await preview("보안 문서.docx", (view) => view.querySelector(".document-status.locked"));
    verify("보안 프로그램으로 잠긴 문서는 이유를 안내", secured.textContent.includes("보안 프로그램"));
    await close();
  });

  await section("편집 중인 사람", async () => {
    // 윈도우에서는 실제로 잠긴 파일만 편집 중으로 본다. 여기서는 잠그지 않으므로 남은 ~$ 파일을 무시하는지 확인한다.
    const shared = await preview("공동 작업.docx", (view) => view.textContent.includes("공동 작업 문서"));
    const status = shared.querySelector(".document-status")?.textContent ?? "";
    if (/Win/.test(navigator.platform)) verify("비정상 종료로 남은 잠금 파일은 무시", !status.includes("편집 중"));
    else verify("지금 편집 중인 사람 이름 표시", status.includes("김예시"));
    await close();
  });

  await section("빠른 검색 창과 같은 내용", async () => {
    // 빠른 검색 창도 같은 요청과 같은 화면 요소를 쓴다. 창 조작은 quick 묶음에서 확인한다.
    const read = await request("documentPreview", { rootId: kit.root().id, path: "문서/설계 보고서.hwp" });
    verify("빠른 검색 미리보기에 쓰는 요청이 같은 글·표·그림을 돌려줌", read.blocks.some((block) => block.type === "table") && read.image.startsWith("data:image/png") && !read.notice);
    await pause();
    verify("미리보기를 닫으면 목록으로 초점이 돌아옴", !!document.activeElement?.closest(".explorer-pane") && !!find("공동 작업.docx"));
  });

  await kit.finish();
})();
