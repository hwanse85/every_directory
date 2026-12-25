// 업무 기능 E2E의 공용 도우미: 화면을 사람처럼 조작하고, 구역마다 따로 검사해 한 곳이 실패해도 나머지를 계속 확인한다.
window.edKit = (suite) => {
  const invoke = window.__TAURI_INTERNALS__.invoke;
  const report = { suite, tests: [], errors: [], passed: false };
  let root;
  window.addEventListener("error", (event) => report.errors.push(event.message));
  window.addEventListener("unhandledrejection", (event) => report.errors.push(String(event.reason)));
  // 엔진에 직접 요청한다. 화면 조작의 결과를 디스크에서 확인할 때 쓴다.
  const request = (kind, payload = {}) => invoke("ed_request", { kind, payload });
  const pause = (ms = 60) => new Promise((resolve) => setTimeout(resolve, ms));
  // 조건이 맞을 때까지 기다린다. 화면에 보이는 알림·메뉴와 고른 항목도 실패 이유에 남긴다.
  async function until(check, label, ms = 10000) {
    const end = Date.now() + ms;
    while (Date.now() < end) {
      const value = await check();
      if (value) return value;
      await pause(40);
    }
    const text = (selector) => [...document.querySelectorAll(selector)].map((item) => item.textContent).join(" / ").slice(0, 300) || "없음";
    throw new Error(`시간 초과: ${label} · 알림 ${text(".toast")} · 메뉴 ${text('[role="menu"]')} · 선택 ${text(".file-row.selected .file-name")}`);
  }
  function verify(name, condition, detail) {
    if (!condition) throw new Error(`검증 실패: ${name}${detail === undefined ? "" : ` · ${JSON.stringify(detail)}`}`);
    report.tests.push({ name, passed: true, ...(detail === undefined ? {} : { detail }) });
  }
  // React가 알아채도록 입력칸·선택 상자의 값을 바꾼다.
  function set(input, value) {
    if (!input) throw new Error("입력란 없음");
    const type = { SELECT: HTMLSelectElement, TEXTAREA: HTMLTextAreaElement }[input.tagName] ?? HTMLInputElement;
    Object.getOwnPropertyDescriptor(type.prototype, "value").set.call(input, value);
    input.dispatchEvent(new Event(input.tagName === "SELECT" ? "change" : "input", { bubbles: true }));
  }
  const key = (target, name, extra = {}) => target.dispatchEvent(new KeyboardEvent("keydown", { key: name, bubbles: true, cancelable: true, ...extra }));
  const mac = /Mac/.test(navigator.platform);
  const command = mac ? { metaKey: true } : { ctrlKey: true };
  const pane = (number) => document.querySelector(number ? `.explorer-pane[aria-label="탐색창 ${number}"]` : ".explorer-pane.active");
  const rows = (number) => [...pane(number).querySelectorAll(".file-row")];
  const find = (name, number) => rows(number).find((row) => row.title.split(/[\\/]/).pop() === name);
  // 목록은 보이는 행만 그린다. 행이 없으면 맨 위부터 내려가며 화면에 꺼낸다.
  async function bring(name, number) {
    const scroller = pane(number)?.querySelector(".file-scroll");
    for (let top = 0; scroller && !find(name, number) && top < scroller.scrollHeight; top += Math.max(100, scroller.clientHeight)) {
      scroller.scrollTop = top;
      scroller.dispatchEvent(new Event("scroll"));
      await pause(40);
    }
    return find(name, number);
  }
  // 맨 위에 열린 창
  const dialog = () => [...document.querySelectorAll("dialog[open]")].at(-1);
  // 글자나 이름표가 같은 단추를 찾는다.
  const button = (text, within = dialog() ?? document) => [...within.querySelectorAll("button")].find((item) => !item.disabled && (item.textContent.trim() === text || item.getAttribute("aria-label") === text));
  const press = async (text, within) => (await until(() => button(text, typeof within === "function" ? within() : within), `단추 ${text}`)).click();
  const list = async (path = "") => (await request("list", { rootId: root.id, path })).map((entry) => entry.name).sort();
  const operation = (action, paths, extra = {}) => request("operation", { action, entries: paths.map((path) => ({ rootId: root.id, path })), ...extra });
  const content = async (path) => (await request("documentPreview", { rootId: root.id, path })).blocks.map((block) => block.text ?? JSON.stringify(block.rows)).join("\n");
  const plain = (path) => path.replace(/^\\\\\?\\(UNC\\)?/, (_, unc) => (unc ? "\\\\" : ""));
  // 연결 폴더 안의 위치를 운영체제 경로로 바꾼다.
  function absolute(path = "") {
    const base = plain(root.absolutePath);
    const separator = base.includes("\\") ? "\\" : "/";
    return [base, ...path.split("/").filter(Boolean)].join(separator);
  }
  // 폴더 경로의 표기(구분 기호·끝 기호·자모)를 맞춘다.
  const folder = (path) => path.split(/[\\/]/).filter(Boolean).join("/").normalize();
  // 주소 입력으로 폴더를 열고, 그 폴더의 expected 파일이 보일 때까지 기다린다. 이전 폴더에 있는 같은 이름의 파일과 헷갈리지 않는다.
  async function go(path, expected, number = 1) {
    const target = path.startsWith("/") || /^[A-Z]:/i.test(path) ? path : absolute(path);
    pane(number).querySelector(".breadcrumbs").dispatchEvent(new MouseEvent("dblclick", { bubbles: true }));
    const address = await until(() => pane(number).querySelector(".address-form input"), "주소 입력칸");
    set(address, target);
    await pause();
    pane(number).querySelector(".address-form").requestSubmit();
    if (expected) await until(async () => { const row = await bring(expected, number); return row && folder(row.title) === folder(`${target}/${expected}`); }, `${path || "맨 위 폴더"}에서 ${expected} 표시`);
    await until(() => !pane(number).querySelector('[aria-label="추가 파일 도구"]').disabled, "목록 준비");
  }
  // 목록에서 파일을 고르고 초점을 둔다. 여러 개면 Ctrl/⌘로 더한다.
  async function select(names, number = 1) {
    for (const [index, name] of [names].flat().entries()) {
      const row = await until(() => bring(name, number), `목록의 ${name}`);
      row.dispatchEvent(new MouseEvent("click", { bubbles: true, cancelable: true, ...(index ? command : {}) }));
      await until(() => find(name, number)?.classList.contains("selected"), `${name} 선택`);
    }
    find([names].flat().at(-1), number).focus();
    await pause();
  }
  // 고른 파일에서 오른쪽 단추 메뉴를 열고 항목을 차례로 누른다.
  async function menu(name, ...labels) {
    const row = name ? find(name) : pane().querySelector(".file-list, .file-table, .explorer-files") ?? pane();
    row.dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true, clientX: 420, clientY: 320 }));
    for (const label of labels) {
      const item = await until(() => [...document.querySelectorAll('[role="menuitem"]')].find((item) => item.textContent.includes(label)), `메뉴 ${label}`);
      if (item.disabled) throw new Error(`메뉴 비활성: ${label}`);
      // 하위 메뉴는 포인터를 올려 연다. Windows에서 ‘새로 만들기’를 누르면 운영체제 메뉴가 뜬다.
      if (item.getAttribute("aria-haspopup")) item.dispatchEvent(new PointerEvent("pointerover", { bubbles: true, pointerType: "mouse" }));
      else item.click();
      await pause(80);
    }
  }
  // 화면에 나온 단추·입력칸·창 가운데 이름표가 없는 것을 모은다. 화면 낭독기는 이 이름을 읽는다.
  const unnamed = new Set();
  function checkNames() {
    for (const item of document.querySelectorAll('button, a[href], input, select, textarea, dialog[open], [role="button"], [role="menuitem"], [role="tab"], [role="option"]')) {
      if (!item.getClientRects().length) continue;
      const labelled = (item.getAttribute("aria-labelledby") ?? "").split(/\s+/).map((id) => document.getElementById(id)?.textContent);
      const labels = [...(item.labels ?? [])].map((label) => label.textContent);
      const text = ["SELECT", "TEXTAREA", "DIALOG"].includes(item.tagName) ? "" : item.textContent;
      if (![item.getAttribute("aria-label"), ...labelled, ...labels, item.title, text].some((name) => name?.trim())) unnamed.add(item.outerHTML.slice(0, 160));
    }
  }
  const toast = () => document.querySelector(".toast");
  // 운영체제의 저장 창을 한 번 대신해 정한 경로로 답한다.
  function answerSave(path) {
    const original = window.fetch;
    window.fetch = (url, options) => {
      if (!decodeURIComponent(String(url)).includes("plugin:dialog|save")) return original(url, options);
      window.fetch = original;
      return Promise.resolve(new Response(JSON.stringify(path), { headers: { "Tauri-Response": "ok", "content-type": "application/json" } }));
    };
  }
  // 화면을 밝은 모양과 어두운 모양 그림으로 남긴다. EVERY_DIRECTORY_SHOTS 폴더를 지정했을 때만 동작한다.
  async function shot(name) {
    if (!(await request("smokeShot", { name: `${suite}-${name}` }))) return;
    await pause(700);
    const { theme } = document.documentElement.dataset;
    document.documentElement.dataset.theme = theme === "dark" ? "light" : "dark";
    await pause(300);
    await request("smokeShot", { name: `${suite}-${name}-other` });
    await pause(700);
    document.documentElement.dataset.theme = theme;
  }
  // 구역 하나를 검사한다. 실패하면 이유와 화면을 남기고 열린 창을 닫은 뒤 다음 구역으로 간다.
  async function section(name, run) {
    try {
      await run();
    } catch (error) {
      report.errors.push(`[${name}] ${error}`);
      report.screen ??= document.body.innerText.slice(-2500);
      for (let count = 0; dialog() && count < 3; count++) { dialog().dispatchEvent(new Event("cancel", { cancelable: true })); await pause(150); }
    }
  }
  async function start() {
    await until(() => pane(1)?.querySelector(".file-row"), "초기 목록", 30000);
    root = (await request("init")).find((item) => !item.browse && !item.demo);
    setInterval(checkNames, 300);
    return root;
  }
  async function finish() {
    await section("이름표", async () => verify("화면에 나온 모든 단추·입력칸·창에 이름표가 있음", !unnamed.size, unnamed.size ? [...unnamed] : undefined));
    report.passed = !report.errors.length;
    report.finished = new Date().toISOString();
    await request("smokeReport", report);
  }
  return { invoke, request, report, pause, until, verify, set, key, mac, command, pane, rows, find, dialog, button, press, list, operation, content, plain, absolute, go, select, menu, toast, answerSave, shot, section, start, finish, root: () => root };
};
