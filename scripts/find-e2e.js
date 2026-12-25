// 찾기 E2E: 관련도 순서, 지금 폴더에서 찾기, 기간 단추, 하이픈 없는 문서 번호, 본문 찾기, 최근 문서를 화면에서 확인한다.
(async () => {
  const kit = window.edKit("find");
  const { until, verify, set, key, button, press, go, find, menu, section, pane } = kit;
  const panel = () => document.querySelector(".search-panel");
  const input = () => panel().querySelector('[aria-label="파일 검색"]');
  const row = (name) => [...panel().querySelectorAll(".file-row")].find((item) => item.querySelector(".file-name").textContent.trim() === name);
  const names = () => [...panel().querySelectorAll(".file-row")].map((item) => item.querySelector(".file-name").textContent.trim());
  const same = (found, expected) => found.length === expected.length && expected.every((name) => found.includes(name));
  // 검색어를 넣고, 찾기가 끝나 결과가 조건에 맞을 때까지 기다린다.
  async function search(query, ready) {
    set(input(), query);
    return found(ready, `검색 ${query}`);
  }
  async function found(ready, label) {
    try {
      return await until(() => !panel().querySelector(".result-summary .spin") && ready(names()) && names(), label);
    } catch (error) {
      throw new Error(`${error} · 결과 ${JSON.stringify(names())}`);
    }
  }
  // 검색어와 조건을 모두 비운다.
  async function reset() {
    await press("검색 및 탐색", document);
    await until(() => !input().value && button("지금 보는 폴더에서만 찾기", panel()).getAttribute("aria-pressed") === "false", "조건 비우기");
  }
  await kit.start();

  await section("관련도 순서", async () => {
    const order = await search("계약", (list) => list.length === 9);
    verify("이름이 같은 것 → 앞부분이 같은 것(최근 수정부터) → 들어 있는 것 순서", order.slice(0, 3).every((name) => ["계약", "계약.txt"].includes(name)) && order.slice(3, 5).join() === "계약 검토.txt,계약 변경.txt", order);
    verify("기본 순서를 화면에 표시", panel().querySelector(".result-order").textContent === "관련도순");
    await press("이름으로 정렬", panel);
    await found((list) => list.indexOf("지난 계약서.txt") > list.indexOf("변경 계약서.txt") && list.at(-1) === "회의 계약 목록.txt", "이름순");
    await press("관련도순으로", panel);
    await found((list) => list.join() === order.join(), "관련도순으로 되돌리기");
    verify("열로 정렬한 뒤 단추 하나로 관련도순 복귀", true);
  });

  await section("지금 폴더에서 찾기", async () => {
    await go("업무/2026/계약", "용역 계약서.hwp");
    await press("지금 보는 폴더에서만 찾기", panel);
    await found((list) => same(list, ["용역 계약서.hwp", "변경 계약서.txt"]), "지금 폴더 안 결과");
    verify("지금 보는 폴더와 하위 폴더에서만 찾음", input().placeholder.includes("계약"));
    await kit.shot("within");
    await go("도면", "ABC-129-MD-045.dwg");
    verify("탐색창을 옮겨도 고른 폴더는 그대로", panel().querySelector('[aria-label="검색할 폴더"]').selectedOptions[0].textContent.includes("‘계약’") && names().length === 2);
    await press("지금 보는 폴더에서만 찾기", panel);
    await found((list) => list.length === 9, "전체에서 다시 찾기");
    verify("같은 단추로 전체 찾기로 복귀", true);
  });

  await section("탐색창에서 하위 폴더까지 찾기", async () => {
    await reset();
    await go("업무", "2025");
    const filter = pane(1).querySelector('[aria-label="탐색창 1 파일 필터"]');
    set(filter, "계약서");
    await press("하위 폴더까지 찾기", () => pane(1).querySelector(".empty-files"));
    await found((list) => same(list, ["용역 계약서.hwp", "변경 계약서.txt", "지난 계약서.txt"]), "빈 필터 결과에서 이어 찾기");
    verify("필터 결과가 없으면 단추로 하위 폴더까지 찾음", input().value === "계약서");
    set(filter, "지난");
    key(filter, "Enter");
    await found((list) => same(list, ["지난 계약서.txt"]), "필터에서 Enter");
    verify("필터에서 Enter로 하위 폴더까지 찾음", input().value === "지난");
    set(filter, "");
    set(input(), "계약서");
    await until(() => find("2025"), "폴더 목록");
    await menu("2026", "이 폴더에서 찾기");
    await found((list) => same(list, ["용역 계약서.hwp", "변경 계약서.txt"]), "폴더 메뉴에서 찾기");
    verify("폴더 메뉴의 ‘이 폴더에서 찾기’", true);
  });

  await section("기간 단추", async () => {
    await reset();
    const day = 86_400_000;
    const thisYear = (days) => new Date(Date.now() - days * day).getFullYear() === new Date().getFullYear();
    await press("오늘", panel);
    await found((list) => list.includes("회의 계약 목록.txt") && !list.includes("계약 검토.txt"), "오늘");
    await press("7일", panel);
    await found((list) => list.includes("계약 검토.txt") && !list.includes("계약 변경.txt"), "7일");
    await kit.shot("period");
    await press("30일", panel);
    await found((list) => list.includes("계약 변경.txt") && !list.includes("계약.txt"), "30일");
    await press("올해", panel);
    await found((list) => !list.includes("지난 계약서.txt") && list.includes("계약.txt") === thisYear(40), "올해");
    await press("올해", panel);
    await found((list) => list.includes("지난 계약서.txt"), "전체 기간");
    verify("오늘·7일·30일·올해를 한 번 눌러 좁히고 다시 눌러 풂", true);
  });

  await section("문서 번호", async () => {
    await reset();
    await search("abc123", (list) => same(list, ["ABC-123-MD_045 개정2.dwg"]));
    verify("하이픈 없이 친 문서 번호를 찾고 일치한 부분을 표시", row("ABC-123-MD_045 개정2.dwg").querySelector("mark").textContent === "ABC-123");
  });

  await section("본문 찾기", async () => {
    await reset();
    await search("위약금", (list) => !list.length);
    await press("문서 본문에서도 찾기", panel);
    await until(() => button("본문 찾기 켜기", panel()), "본문 찾기 안내");
    await kit.shot("content-ask");
    verify("처음 켤 때 이 PC에만 색인한다고 안내", panel().textContent.includes("이 PC에만"));
    await press("본문 찾기 켜기", panel);
    await found((list) => same(list, ["위약 안내.docx"]), "본문에서 찾기");
    const sentence = row("위약 안내.docx").querySelector(".file-snippet");
    verify("이름에 없는 말을 본문에서 찾고 일치한 문장을 표시", sentence.textContent.includes("위약금은 계약 금액의 10%로 한다") && sentence.querySelector("mark").textContent === "위약금", sentence.textContent);
    await search("계약", (list) => list.includes("위약 안내.docx") && list.includes("계약.txt"));
    await kit.shot("content");
    // 칸이 셋째 줄로 밀리면 글자가 고른 행의 강조와 어긋난다.
    const line = row("위약 안내.docx").getBoundingClientRect();
    const spilled = [...row("위약 안내.docx").children].filter((cell) => { const box = cell.getBoundingClientRect(); return box.top < line.top - 1 || box.bottom > line.bottom + 1; });
    verify("문장이 붙은 행의 글자와 단추가 행 안에 있음", !spilled.length, spilled.length ? spilled.map((cell) => cell.className) : undefined);
    verify("이름이 맞은 파일을 본문이 맞은 파일보다 먼저 표시", names().indexOf("위약 안내.docx") > names().indexOf("회의 계약 목록.txt"));
    [...panel().querySelectorAll(".case-option")].find((label) => label.textContent.includes("본문")).querySelector("input").click();
    await found((list) => !list.includes("위약 안내.docx"), "본문 끄기");
    verify("본문을 끄면 이름에서만 찾음", !panel().querySelector(".file-snippet"));
  });

  await section("최근 문서", async () => {
    await press("최근 문서", document);
    // ‘회의 메모.docx’는 앞에서 찾은 ‘계약’과 이름도 본문도 맞지 않아, 목록이 바뀌어야만 나온다.
    const recent = await found((list) => list.includes("회의 메모.docx"), "최근 문서");
    verify("검색어 없이 최근에 수정한 문서만 최신순으로 표시", same(recent.slice(0, 3), ["회의 계약 목록.txt", "용역 계약서.hwp", "변경 계약서.txt"]) && recent.slice(3).join() === "계약 검토.txt,위약 안내.docx,회의 메모.docx,ABC-123-MD_045 개정2.dwg,계약 변경.txt,ABC-129-MD-045.dwg,계약.txt,지난 계약서.txt", recent);
    verify("최근 문서의 순서 표시", panel().querySelector(".result-order").textContent === "최근 수정순");
  });

  await section("조건 저장", async () => {
    await reset();
    await go("업무/2026/계약", "용역 계약서.hwp");
    await press("지금 보는 폴더에서만 찾기", panel);
    await press("오늘", panel);
    await search("계약서", (list) => list.length === 2);
    await press("검색 조건 저장", panel);
    const name = await until(() => kit.dialog()?.querySelector("input"), "저장 이름");
    set(name, "올해 계약서");
    await press("저장");
    await reset();
    await press("올해 계약서", document);
    await found((list) => same(list, ["용역 계약서.hwp", "변경 계약서.txt"]), "저장한 검색 열기");
    verify("폴더·기간 조건까지 저장하고 다시 엶", button("오늘", panel()).getAttribute("aria-pressed") === "true" && button("지금 보는 폴더에서만 찾기", panel()).getAttribute("aria-pressed") === "true");
    await search("없는 문서", (list) => !list.length);
    await press("유형·폴더·기간 조건 지우기", panel);
    verify("결과가 없으면 조건 지우기 제공", button("오늘", panel()).getAttribute("aria-pressed") === "false");
  });

  await section("색인하지 않은 폴더", async () => {
    await reset();
    const base = kit.absolute();
    await go(base.replace(/[\\/][^\\/]+$/, "").concat(base.includes("\\") ? "\\" : "/", "색인 밖 폴더"), "하위");
    await press("지금 보는 폴더에서만 찾기", panel);
    await until(() => button("연결하고 찾기", panel()), "연결 안내");
    await press("연결하고 찾기", panel);
    await search("보고서", (list) => same(list, ["바깥 보고서.txt"]));
    verify("색인하지 않은 폴더는 연결해서 바로 찾음", true);
  });

  await kit.finish();
})();
