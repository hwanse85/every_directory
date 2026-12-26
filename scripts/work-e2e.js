// 업무 흐름 E2E: 모음(여러 폴더에서 담아 보내기), 버전 모아 보기, 새 버전, 글·그림 붙여넣기, 여러 폴더 만들기, 목록으로 이름 바꾸기를 화면에서 확인한다.
(async () => {
  const kit = window.edKit("work");
  const { invoke, request, until, verify, set, key, command, press, go, find, select, menu, dialog, toast, list, content, section, pane, pause } = kit;
  const clip = (action, id = null) => invoke("clipboard_control", { action, id, destination: null, query: null });
  // 지금 운영체제 클립보드에 든 것을 읽는다.
  async function copied() {
    await clip("capture");
    const [item] = (await clip("list")).items;
    return clip("read", item.id);
  }
  const names = (list = ".picked-files") => [...dialog().querySelectorAll(`${list} .picked-file strong`)].map((item) => item.firstChild.textContent);
  const same = (found, expected) => found.length === expected.length && expected.every((name, index) => found[index] === name);
  const sidebar = () => [...document.querySelectorAll(".sidebar-nav")].find((item) => item.textContent.startsWith("모음"));
  // 사이드바에서 모음 창을 열고 담은 항목이 모두 읽힐 때까지 기다린다.
  async function basket() {
    sidebar().click();
    return until(() => dialog()?.classList.contains("basket-dialog") && !dialog().textContent.includes("확인하는 중") && dialog(), "모음 창");
  }
  const says = (text) => until(() => toast()?.textContent.includes(text), `알림 ${text}`);
  await kit.start();

  await section("모음에 담기", async () => {
    await go("업무/계약", "용역 계약서_v1.txt");
    await select(["용역 계약서_v1.txt", "용역 계약서_v2.txt"]);
    key(document.activeElement, "b", command);
    await says("2개를 모음에 담았습니다");
    verify("단축키로 고른 두 파일을 모음에 담음", sidebar().querySelector(".nav-count").textContent === "2");
    await go("업무/보고", "용역 계약서_진짜최종.txt");
    await menu("용역 계약서_진짜최종.txt", "모음에 담기");
    await says("모두 3개");
    verify("오른쪽 단추 메뉴로 다른 폴더의 파일을 더 담음", true);
    key(find("용역 계약서_진짜최종.txt"), "b", command);
    await says("이미 모음에 담긴");
    verify("같은 파일은 두 번 담지 않음", sidebar().querySelector(".nav-count").textContent === "3");
    const panel = document.querySelector(".search-panel");
    set(panel.querySelector('[aria-label="파일 검색"]'), "배관도");
    const row = await until(() => [...panel.querySelectorAll(".file-row")].find((item) => item.textContent.includes("배관도.txt")), "검색 결과");
    row.dispatchEvent(new MouseEvent("click", { bubbles: true }));
    await press("모음에 담기", () => panel.querySelector(".search-selection") ?? document.createElement("div"));
    await says("모두 4개");
    verify("검색 결과에서도 단추로 담음", true);
    await press("모음 열기", () => toast());
    await until(() => dialog()?.querySelectorAll(".picked-detail").length === 4, "모음 목록");
    verify("알림의 단추로 모음을 열어 담은 차례대로 이름·폴더·날짜·크기를 확인", same(names(), ["용역 계약서_v1.txt", "용역 계약서_v2.txt", "용역 계약서_진짜최종.txt", "배관도.txt"]) && dialog().textContent.includes("4개"), names());
    await kit.shot("basket");
  });

  await section("모음 보내기", async () => {
    if (!dialog()) await basket();
    await press("압축해서 복사");
    await says("붙여넣어 보내세요");
    const zip = await copied();
    verify("담은 항목을 ZIP 하나로 묶어 파일 클립보드에 넣음", zip.paths?.length === 1 && zip.paths[0].endsWith(".zip"), zip.paths?.map((path) => path.split(/[\\/]/).pop()));
    await basket();
    await press("파일 복사");
    await says("4개를 복사했습니다");
    verify("파일 네 개를 그대로 파일 클립보드에 넣음", (await copied()).paths?.length === 4);
    await basket();
    await press("경로 복사");
    await says("경로 4개를 복사했습니다");
    const paths = (await copied()).text.split("\n");
    verify("전체 경로를 한 줄에 하나씩 복사", paths.length === 4 && paths[0] === kit.absolute("업무/계약/용역 계약서_v1.txt"), paths.length);
    await basket();
    kit.answerSave(kit.absolute("업무/모음 목록.csv"));
    await press("목록 저장…");
    await says("목록 4개를 저장했습니다");
    const table = await content("업무/모음 목록.csv");
    const first = (await request("list", { rootId: kit.root().id, path: "업무/계약" })).find((entry) => entry.name === "용역 계약서_v1.txt");
    // 표에 적힌 시각을 이 컴퓨터의 시각으로 읽으면 실제로 고친 시각과 같아야 한다.
    const written = table.match(/용역 계약서_v1\.txt.*?(\d{4}-\d\d-\d\d) (\d\d:\d\d:\d\d)/s);
    verify("담은 항목의 이름·경로·크기·수정일을 표로 저장하고 시각은 화면과 같음", table.includes(kit.absolute("업무/계약/용역 계약서_v1.txt").replaceAll("\\", "\\\\")) && Math.abs(new Date(`${written?.[1]}T${written?.[2]}`) - first.modified) < 1000, written?.slice(1));
  });

  await section("모음을 한 폴더로", async () => {
    await go("모을 곳", "안내.txt");
    await basket();
    const target = () => dialog().querySelector('[aria-label="활성 탐색창 폴더로 모으기"]');
    verify("활성 탐색창의 폴더를 모을 곳으로 보여 줌", target().textContent.includes("모을 곳"));
    await press("복사", target);
    await until(async () => (await list("모을 곳")).length === 5, "모음 복사");
    await until(() => !dialog() && toast()?.querySelector(".toast-action")?.textContent === "실행 취소", "복사 완료 알림");
    verify("흩어진 네 파일을 지금 폴더로 한 번에 복사하고 실행 취소를 제안", (await list("업무/계약")).length === 3);
    toast().querySelector(".toast-action").click();
    await until(async () => (await list("모을 곳")).length === 1, "복사 취소");
    await basket();
    await press("ZIP 만들기", target);
    const made = await until(async () => (await list("모을 곳")).find((name) => /^모음_\d{8}\.zip$/.test(name)), "모음 ZIP");
    verify("담은 항목을 날짜가 붙은 ZIP으로 만듦", true, made);
    await kit.operation("trash", ["도면/배관도.txt"]);
    await basket();
    await until(() => dialog().querySelector(".picked-file.missing"), "없어진 항목 표시");
    verify("옮기거나 지운 항목은 찾을 수 없음으로 표시", dialog().querySelector(".picked-file.missing").textContent.includes("배관도.txt"));
    await press("찾을 수 없는 1개 빼기");
    await until(() => dialog().querySelectorAll(".picked-file").length === 3, "없어진 항목 빼기");
    await press("용역 계약서_v2.txt 모음에서 빼기");
    await until(() => dialog().querySelectorAll(".picked-file").length === 2, "항목 하나 빼기");
    await press("이동", target);
    await until(async () => (await list("모을 곳")).length === 4, "모음 이동");
    await until(() => !sidebar().querySelector(".nav-count"), "이동 뒤 모음 비움");
    verify("이동하면 원래 폴더에서 옮겨지고 모음은 비워짐", !(await list("업무/계약")).includes("용역 계약서_v1.txt") && (await list("업무/계약")).includes("용역 계약서_v2.txt"));
    await kit.operation("undo", []);
    await until(async () => (await list("업무/계약")).includes("용역 계약서_v1.txt"), "이동 취소");
    // 받을 폴더에 같은 이름이 있어 건너뛴 파일은 옮겨지지 않았으므로 모음에 남아야 한다.
    await kit.operation("copy", ["업무/계약/용역 계약서_v1.txt"], { destination: { rootId: kit.root().id, path: "모을 곳" } });
    await go("업무/계약", "용역 계약서_v1.txt");
    await select(["용역 계약서_v1.txt", "용역 계약서_v2.txt"]);
    key(document.activeElement, "b", command);
    await says("모음에 담았습니다");
    await go("모을 곳", "안내.txt");
    await basket();
    await press("이동", target);
    await press("건너뛰기", () => document.querySelector("dialog.conflict-dialog[open]") ?? document.createElement("div"));
    await says("옮기지 않은 1개는 모음에 남겼습니다");
    verify("이름이 겹쳐 건너뛴 파일은 모음에 남고 나머지만 옮김", sidebar().querySelector(".nav-count").textContent === "1" && (await list("업무/계약")).includes("용역 계약서_v1.txt") && !(await list("업무/계약")).includes("용역 계약서_v2.txt"));
    await kit.operation("undo", []);
    await kit.operation("undo", []);
    await until(async () => (await list("업무/계약")).includes("용역 계약서_v2.txt") && (await list("모을 곳")).length === 2, "건너뛴 이동 취소");
    await basket();
    await press("모음 비우기");
    await until(() => dialog()?.textContent.includes("담긴 항목이 없습니다"), "모음 비우기");
    await press("닫기");
    sidebar().click();
    await until(() => dialog()?.textContent.includes("담긴 항목이 없습니다"), "빈 모음 안내");
    await kit.shot("basket-empty");
    await press("닫기");
  });

  await section("버전 모아 보기", async () => {
    await go("업무/계약", "용역 계약서_v1.txt");
    await menu("용역 계약서_v1.txt", "버전", "버전 모아 보기");
    const versions = '[aria-label="같은 문서의 버전"]';
    await until(() => dialog()?.querySelectorAll(`${versions} .picked-detail`).length === 3, "버전 목록");
    verify("다른 폴더에 있는 버전까지 최근에 고친 순서로 보여 줌", same(names(versions), ["용역 계약서_진짜최종.txt", "용역 계약서_v2.txt", "용역 계약서_v1.txt"]), names(versions));
    verify("같은 문서인지 알 수 없는 비슷한 이름은 따로 보여 주고 확인하게 함", same(names('[aria-labelledby="versions-similar"]'), ["용역 계약서_홍길동.txt"]) && dialog().querySelector(".versions-notice").textContent.includes("비슷한 다른 파일"));
    verify("고른 파일보다 새 버전이 있음을 알림", dialog().querySelector(".versions-notice.newer").textContent.includes("2개") && dialog().querySelector(".mark-newest").closest(".picked-file").textContent.includes("용역 계약서_진짜최종.txt"));
    await kit.shot("versions");
    dialog().querySelector('input[type="checkbox"]').click();
    await until(() => dialog().querySelectorAll(".picked-file").length === 2, "고른 파일의 폴더만");
    verify("고른 파일이 있는 폴더만 볼 수 있음", !names().includes("용역 계약서_진짜최종.txt"));
    dialog().querySelector('input[type="checkbox"]').click();
    await press("최신 버전 열기");
    await until(async () => (await request("smokeOpens")).some((item) => String(item.path).endsWith("용역 계약서_진짜최종.txt")), "최신 버전 열기");
    verify("최신 버전을 바로 기본 앱으로 엶", true);
    await press("용역 계약서_진짜최종.txt 위치 열기");
    await until(() => !dialog() && find("용역 계약서_진짜최종.txt")?.classList.contains("selected"), "버전 위치 열기");
    verify("버전이 있는 폴더를 탐색창에서 엶", true);
    // 날짜만 다르면 고친 버전인지 날마다 새로 쓴 문서인지 알 수 없으므로 ‘최신 버전’이라고 단정하지 않는다.
    await menu("운영계획_2026-03-02.txt", "버전", "버전 모아 보기");
    await until(() => dialog()?.querySelectorAll(`${versions} .picked-detail`).length === 2, "날짜만 다른 파일 목록");
    const notice = dialog().querySelector(".versions-notice.newer").textContent;
    verify("날짜만 다른 파일은 버전이라고 단정하지 않고 다른 문서일 수 있음을 알림", notice.includes("최근에 고친 파일이 1개") && notice.includes("다른 문서일 수 있습니다") && notice.includes("가장 최근 파일 열기") && !dialog().textContent.includes("최신"), notice);
    dialog().dispatchEvent(new Event("cancel", { cancelable: true }));
    await until(() => !dialog(), "버전 창 닫기");
  });

  await section("새 버전으로 복제", async () => {
    await go("업무/계약", "용역 계약서_v2.txt");
    await select("용역 계약서_v2.txt");
    key(document.activeElement, "D", { ...command, shiftKey: true });
    await until(() => find("용역 계약서_v3.txt")?.classList.contains("selected"), "새 버전 선택");
    verify("v2를 v3으로 복제하고 바로 선택", (await content("업무/계약/용역 계약서_v3.txt")) === "계약 v2" && toast().textContent.includes("용역 계약서_v3.txt"));
    await menu("주간보고_2026-03-02.txt", "버전", "새 버전으로 복제");
    const now = new Date();
    const today = `주간보고_${now.getFullYear()}-${String(now.getMonth() + 1).padStart(2, "0")}-${String(now.getDate()).padStart(2, "0")}.txt`;
    await until(() => find(today), "오늘 날짜 사본");
    verify("이름의 날짜는 오늘로 바꿔 복제", true, today);
    // 방금 뜬 알림이 파일 메뉴의 아래쪽 항목(휴지통 등)을 덮으면 잘못 누르기 쉽다.
    const shown = () => toast() && getComputedStyle(toast()).visibility;
    const before = shown();
    find(today).dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true, clientX: 420, clientY: 320 }));
    await until(() => document.querySelector(".file-context-menu"), "알림이 있을 때 연 파일 메뉴");
    const during = shown();
    key(document.activeElement, "Escape");
    await until(() => !document.querySelector(".file-context-menu"), "파일 메뉴 닫기");
    verify("파일 메뉴를 여는 동안 알림을 숨기고 닫으면 다시 표시", before === "visible" && during === "hidden" && shown() === "visible", [before, during, shown()]);
  });

  await section("키보드만으로", async () => {
    // 마우스 없이 파일 메뉴를 열고 화살표로 하위 메뉴까지 들어간다.
    await select("용역 계약서_v1.txt");
    key(document.activeElement, "F10", { shiftKey: true });
    const inMenu = () => document.activeElement?.closest('[role="menuitem"]');
    await until(inMenu, "키보드로 연 파일 메뉴");
    for (let step = 0; step < 40 && inMenu().textContent.trim() !== "버전"; step++) { key(inMenu(), "ArrowDown"); await pause(20); }
    key(inMenu(), "ArrowRight");
    await until(() => inMenu()?.textContent.includes("버전 모아 보기"), "키보드로 들어간 하위 메뉴");
    inMenu().click();
    await until(() => dialog()?.classList.contains("versions-dialog"), "키보드로 연 버전 목록");
    dialog().dispatchEvent(new Event("cancel", { cancelable: true }));
    await until(() => !dialog(), "Esc로 닫기");
    verify("파일 메뉴의 하위 메뉴까지 키보드만으로 실행하고 닫으면 파일로 초점 복귀", document.activeElement === find("용역 계약서_v1.txt"));
  });

  await section("글과 그림을 파일로 붙여넣기", async () => {
    await go("모을 곳", "안내.txt");
    await select("안내.txt");
    await invoke("plugin:clipboard-manager|write_text", { text: "회의에서 정한 내용\n1. 일정 확정" });
    key(document.activeElement, "v", command);
    const field = await until(() => pane().querySelector(".rename-field input"), "메모 이름 입력칸");
    verify("복사한 글을 붙여넣으면 날짜가 든 메모 파일을 만들고 바로 이름을 묻음", /^메모 \d{4}-\d\d-\d\d \d{6}\.txt$/.test(field.value), field.value);
    set(field, "회의 결정.txt");
    await pause();
    key(field, "Enter");
    await until(() => find("회의 결정.txt"), "메모 이름 적용");
    verify("붙여넣은 글이 파일에 그대로 저장됨", (await content("모을 곳/회의 결정.txt")).includes("1. 일정 확정"));
    await clip("testImage");
    find("회의 결정.txt").focus();
    key(document.activeElement, "v", command);
    const image = await until(() => pane().querySelector(".rename-field input"), "그림 이름 입력칸");
    verify("캡처한 그림을 붙여넣으면 PNG 파일을 만듦", /^캡처 \d{4}-\d\d-\d\d \d{6}\.png$/.test(image.value), image.value);
    const pasted = image.value;
    key(image, "Escape");
    await until(() => !pane().querySelector(".rename-field"), "이름 입력 끝");
    // 시험용 그림은 2×2 화소(빨강·초록·파랑·흰색)다.
    const saved = await fetch(window.__TAURI_INTERNALS__.convertFileSrc(`${kit.root().id}/모을 곳/${pasted}`, "edfile"));
    const bitmap = await createImageBitmap(await saved.blob());
    const canvas = new OffscreenCanvas(2, 2).getContext("2d");
    canvas.drawImage(bitmap, 0, 0);
    const dots = [...canvas.getImageData(0, 0, 2, 2).data].join();
    verify("붙여넣은 그림의 크기와 화소가 캡처한 그림과 같음", bitmap.width === 2 && bitmap.height === 2 && dots === "255,0,0,255,0,255,0,255,0,0,255,255,255,255,255,255", dots);
  });

  await section("여러 폴더 만들기", async () => {
    await go("새 과제", "안내.txt");
    await menu(undefined, "새로 만들기", "여러 폴더 만들기");
    const text = await until(() => dialog()?.querySelector("textarea"), "폴더 목록 입력칸");
    await until(() => document.activeElement === text, "입력칸 초점");
    verify("창을 열면 바로 붙여넣을 수 있게 입력칸에 초점", true);
    set(text, "01_기획\t회의록\n\t보고서\n02_설계\t나쁜:이름");
    await until(() => dialog().querySelector('[role="alert"]')?.textContent.includes("3번째 줄"), "잘못된 줄 안내");
    verify("쓸 수 없는 이름은 줄 번호로 알리고 만들지 못하게 함", dialog().querySelector(".button.primary").disabled);
    set(text, "01_기획\t회의록\n\t보고서\n02_설계\t도면\n03_시공");
    await until(() => dialog().querySelectorAll(".folder-preview li").length === 6, "폴더 미리보기");
    await kit.shot("folders");
    await press("폴더 6개 만들기");
    await until(() => !dialog() && find("01_기획")?.classList.contains("selected"), "만든 폴더 선택");
    verify("엑셀에서 복사한 칸으로 폴더 여섯 개를 한 번에 만듦", same(await list("새 과제"), ["01_기획", "02_설계", "03_시공", "안내.txt"]) && same(await list("새 과제/01_기획"), ["보고서", "회의록"]) && same(await list("새 과제/02_설계"), ["도면"]));
    find("01_기획").focus();
    key(document.activeElement, "z", command);
    await until(async () => same(await list("새 과제"), ["안내.txt"]), "폴더 만들기 취소");
    verify("한꺼번에 만든 폴더를 실행 취소로 모두 되돌림", true);
  });

  await section("목록으로 이름 바꾸기", async () => {
    await go("사진", "IMG_01.jpg");
    await select(["IMG_01.jpg", "IMG_02.jpg", "IMG_03.jpg"]);
    await menu("IMG_03.jpg", "일괄 이름 변경");
    await press("목록으로");
    const text = await until(() => dialog()?.querySelector('[aria-label="새 이름 목록"]'), "새 이름 목록");
    verify("지금 이름이 채워진 채로 시작", text.value === "IMG_01.jpg\nIMG_02.jpg\nIMG_03.jpg" && dialog().querySelector(".button.primary").disabled);
    set(text, "정문\n후문");
    await until(() => dialog().textContent.includes("고른 항목은 3개인데 새 이름은 2줄"), "줄 수 안내");
    set(text, "정문 전경\n후문 전경\n배관 접속부");
    await until(() => dialog().querySelector(".rename-preview").textContent.includes("배관 접속부.jpg"), "목록 미리보기");
    await kit.shot("rename-list");
    await press("미리보기대로 적용 (3개)");
    await until(async () => same(await list("사진"), ["배관 접속부.jpg", "정문 전경.jpg", "후문 전경.jpg"].sort()), "목록 이름 적용");
    // 준비한 사진은 크기가 1·2·3바이트라 어느 파일이 어느 이름을 받았는지 알 수 있다.
    const sizes = Object.fromEntries((await request("list", { rootId: kit.root().id, path: "사진" })).map((entry) => [entry.name, entry.size]));
    verify("붙여넣은 목록의 순서대로 이름을 바꾸고 확장자는 유지", sizes["정문 전경.jpg"] === 1 && sizes["후문 전경.jpg"] === 2 && sizes["배관 접속부.jpg"] === 3, sizes);
    await until(() => !dialog() && find("정문 전경.jpg"), "바뀐 목록");
    await select(["배관 접속부.jpg", "정문 전경.jpg", "후문 전경.jpg"]);
    await menu("정문 전경.jpg", "일괄 이름 변경");
    await press("목록으로");
    set(await until(() => dialog()?.querySelector('[aria-label="새 이름 목록"]'), "새 이름 목록"), "정문 전경.jpg\t본관 정문\n후문 전경\t본관 후문");
    await press("미리보기대로 적용 (2개)");
    await until(async () => (await list("사진")).includes("본관 후문.jpg"), "두 칸 목록 적용");
    verify("‘현재 이름 → 새 이름’ 두 칸 목록은 이름이 맞는 것만 바꿈", same(await list("사진"), ["배관 접속부.jpg", "본관 정문.jpg", "본관 후문.jpg"]));
  });

  await section("보내기와 경로 복사", async () => {
    await go("업무/계약", "용역 계약서_v2.txt");
    await menu("용역 계약서_v2.txt", "압축해서 복사");
    await says("용역 계약서_v2.zip");
    verify("탐색창에서 고른 파일을 압축해 바로 클립보드에 넣음", (await copied()).paths[0].endsWith("용역 계약서_v2.zip"));
    await menu("용역 계약서_v2.txt", "이름·경로 복사", "따옴표로 감싼 경로");
    await says("따옴표로 감싼 경로 1개");
    verify("띄어쓰기가 있어도 쓸 수 있게 따옴표로 감싼 경로", (await copied()).text === `"${kit.absolute("업무/계약/용역 계약서_v2.txt")}"`);
    await menu("용역 계약서_v2.txt", "이름·경로 복사", "file:// 주소");
    await says("file:// 주소 1개");
    verify("링크로 붙여넣을 file:// 주소", /^file:\/\/\/.*_v2\.txt$/.test((await copied()).text));
    await menu("용역 계약서_v2.txt", "이름·경로 복사", "네트워크 경로");
    await says("서버 주소가 없습니다");
    verify("내 PC의 파일은 네트워크 경로가 없음을 알림", toast().classList.contains("error"));
    await menu("용역 계약서_v2.txt", "다른 앱으로 열기");
    if (kit.mac) {
      const first = await until(() => dialog()?.querySelector(".app-choices button"), "열 앱 목록");
      verify("이 파일을 열 수 있는 앱을 기본 앱부터 보여 줌", first.textContent.includes("기본 앱"));
      await kit.shot("open-with");
      first.click();
    }
    await until(async () => (await request("smokeOpens")).some((item) => String(item.path).endsWith("용역 계약서_v2.txt") && "app" in item), "다른 앱으로 열기 요청");
    verify("고른 앱으로 여는 요청을 보냄", !dialog());
    await menu("용역 계약서_v2.txt");
    await kit.shot("menu");
    key(document.activeElement, "Escape");
    await until(() => !document.querySelector('[role="menu"]'), "메뉴 닫기");
  });

  await section("명령 찾기와 도구 창", async () => {
    key(document.body, "P", { ...command, shiftKey: true });
    const query = await until(() => dialog()?.querySelector('[aria-label="명령 검색어"]'), "명령 찾기 창");
    await until(() => document.activeElement === query, "명령 찾기 초점");
    set(query, "모음");
    await until(() => dialog().textContent.includes("모음 열기"), "모음 명령");
    verify("명령 찾기는 열자마자 입력할 수 있고 새 기능도 찾음", true);
    dialog().dispatchEvent(new Event("cancel", { cancelable: true }));
    await until(() => !dialog(), "명령 찾기 닫기");
    await press("도구 열기", document);
    await until(() => dialog()?.querySelector(".toolbox-grid"), "도구 창");
    await kit.shot("tools");
    dialog().querySelector(".tool-basket").closest("button").click();
    await until(() => dialog()?.classList.contains("basket-dialog"), "도구 창에서 모음 열기");
    verify("도구 창에서도 모음을 엶", true);
    await press("닫기");
  });

  await kit.finish();
})();
