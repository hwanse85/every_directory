import assert from "node:assert/strict";
import { readdirSync, readFileSync } from "node:fs";
import test from "node:test";
import { defaultPreferences } from "../src/preferences";

// 파일 이름·내용·사용 기록이 PC 밖으로 나갈 길이 없는지 확인한다.
test("앱이 외부와 통신하는 곳은 기본으로 꺼진 새 버전 확인뿐이다", () => {
  // 화면(WebView)은 앱 안의 주소에만 연결할 수 있다.
  const { csp } = JSON.parse(readFileSync("src-tauri/tauri.conf.json", "utf8")).app.security as { csp: string };
  const inside = ["'self'", "ipc:", "http://ipc.localhost", "edfile:", "http://edfile.localhost"];
  const connect = csp.split(";").map((part) => part.trim().split(/\s+/)).find(([name]) => name === "connect-src")!.slice(1);
  assert.deepEqual(connect.filter((source) => !inside.includes(source)), []);
  assert.ok(csp.includes("default-src 'self'"));
  // 엔진에는 통신 라이브러리가 없고, 통신 명령(curl)은 새 버전 확인에서만 쓴다.
  assert.doesNotMatch(readFileSync("src-tauri/Cargo.toml", "utf8"), /^(reqwest|ureq|hyper|isahc|attohttpc|curl)\b/m);
  const engine = readdirSync("src-tauri/src").filter((name) => name.endsWith(".rs"));
  const talking = engine.filter((name) => /TcpStream|UdpSocket|WinHttp|URLSession|curl/.test(readFileSync(`src-tauri/src/${name}`, "utf8")));
  assert.deepEqual(talking, ["launcher.rs"]);
  assert.match(readFileSync("src-tauri/src/preferences.rs", "utf8"), /update_check: false/);
  assert.equal(defaultPreferences.updateCheck, false);
});
