import { describe, it, expect, beforeAll, afterAll } from "vitest";
import http from "node:http";
import { execFile } from "node:child_process";
import { promisify } from "node:util";
import { mkdtempSync, writeFileSync, rmSync } from "node:fs";
import { createHash } from "node:crypto";
import { join, resolve } from "node:path";
import { tmpdir } from "node:os";
import { extractHex } from "../../scripts/verify-release-assets.mjs";

const execFileAsync = promisify(execFile);
const SCRIPT = resolve(process.cwd(), "scripts/verify-release-assets.mjs");

async function runCli(env) {
  try {
    const { stdout, stderr } = await execFileAsync(process.execPath, [SCRIPT], {
      env: { ...process.env, ...env },
      timeout: 15_000,
    });
    return { code: 0, stdout, stderr };
  } catch (e) {
    return {
      code: typeof e.code === "number" ? e.code : 1,
      stdout: e.stdout || "",
      stderr: e.stderr || e.message || "",
    };
  }
}

describe("verify-release-assets", () => {
  let server;
  let baseUrl;
  let workDir;
  let exePath;
  let exeBytes;
  let exeSha;
  let state;

  beforeAll(async () => {
    workDir = mkdtempSync(join(tmpdir(), "coloop-verify-assets-"));
    exePath = join(workDir, "CoLoop-0.4.0-windows-x64.exe");
    exeBytes = Buffer.from("fake-coloop-exe-binary-payload-v0.4.0");
    writeFileSync(exePath, exeBytes);
    exeSha = createHash("sha256").update(exeBytes).digest("hex");

    state = { release: null, exeContent: exeBytes, shaContent: `sha256: ${exeSha}\n` };

    server = http.createServer((req, res) => {
      res.setHeader("Connection", "close");
      const url = req.url || "";
      if (url === "/repos/o/r/releases/42") {
        res.writeHead(200, { "Content-Type": "application/json" });
        res.end(JSON.stringify(state.release));
        return;
      }
      if (url === "/repos/o/r/releases?per_page=100") {
        res.writeHead(200, { "Content-Type": "application/json" });
        res.end(JSON.stringify([state.release]));
        return;
      }
      if (url === "/repos/o/r/releases/assets/101") {
        if (req.headers.accept !== "application/octet-stream") {
          res.writeHead(406);
          res.end("need octet-stream");
          return;
        }
        // 模拟 GitHub API 重定向到对象存储
        res.writeHead(302, { Location: `${baseUrl}/cdn/exe` });
        res.end();
        return;
      }
      if (url === "/cdn/exe") {
        res.writeHead(200, { "Content-Type": "application/octet-stream" });
        res.end(state.exeContent);
        return;
      }
      if (url === "/repos/o/r/releases/assets/102") {
        res.writeHead(200, { "Content-Type": "application/octet-stream" });
        res.end(state.shaContent);
        return;
      }
      res.writeHead(404);
      res.end("not found");
    });

    await new Promise((resolveListen) => server.listen(0, "127.0.0.1", resolveListen));
    const { port } = server.address();
    baseUrl = `http://127.0.0.1:${port}`;
  });

  afterAll(async () => {
    await new Promise((resolveClose) => server.close(resolveClose));
    rmSync(workDir, { recursive: true, force: true });
  });

  function makeRelease(overrides = {}) {
    return {
      id: 42,
      tag_name: "v0.4.0",
      draft: true,
      prerelease: false,
      body: `sha256: ${exeSha}\n\n## v0.4.0\n- notes`,
      assets: [
        {
          name: "CoLoop-0.4.0-windows-x64.exe",
          url: `${baseUrl}/repos/o/r/releases/assets/101`,
          browser_download_url: `${baseUrl}/broken-browser-url`,
        },
        {
          name: "CoLoop-0.4.0-windows-x64.exe.sha256",
          url: `${baseUrl}/repos/o/r/releases/assets/102`,
          browser_download_url: `${baseUrl}/broken-sha-url`,
        },
      ],
      ...overrides,
    };
  }

  function baseEnv(extra = {}) {
    return {
      TAG: "v0.4.0",
      GITHUB_TOKEN: "test-token",
      GITHUB_REPOSITORY: "o/r",
      EXE_PATH: exePath,
      GITHUB_API_BASE: baseUrl,
      RELEASE_ID: "",
      SHA256: "",
      ...extra,
    };
  }

  it("extracts lowercase sha256 hex", () => {
    expect(extractHex(`sha256: ${exeSha.toUpperCase()}`)).toBe(exeSha);
    expect(extractHex("no hash here")).toBeNull();
  });

  it("passes via RELEASE_ID and downloads draft assets through asset.url with redirect", async () => {
    state.release = makeRelease();
    state.exeContent = exeBytes;
    state.shaContent = `sha256: ${exeSha}\n`;
    const res = await runCli(baseEnv({ RELEASE_ID: "42" }));
    expect(res.code).toBe(0);
    expect(res.stdout).toContain("校验通过：v0.4.0 (id=42)");
  });

  it("falls back to listing /releases when RELEASE_ID is omitted", async () => {
    state.release = makeRelease();
    const res = await runCli(baseEnv());
    expect(res.code).toBe(0);
    expect(res.stdout).toContain("校验通过：v0.4.0");
  });

  it("rejects non-draft and prerelease releases", async () => {
    state.release = makeRelease({ draft: false });
    const r1 = await runCli(baseEnv({ RELEASE_ID: "42" }));
    expect(r1.code).toBe(1);
    expect(r1.stderr).toContain("不是 draft");

    state.release = makeRelease({ prerelease: true });
    const r2 = await runCli(baseEnv({ RELEASE_ID: "42" }));
    expect(r2.code).toBe(1);
    expect(r2.stderr).toContain("prerelease");
  });

  it("rejects exe hash mismatch, .sha256 mismatch, and body hash mismatch", async () => {
    state.release = makeRelease();
    state.exeContent = Buffer.from("tampered");
    const r1 = await runCli(baseEnv({ RELEASE_ID: "42" }));
    expect(r1.code).toBe(1);
    expect(r1.stderr).toContain("exe 摘要不一致");

    state.exeContent = exeBytes;
    state.shaContent = `sha256: ${"0".repeat(64)}\n`;
    const r2 = await runCli(baseEnv({ RELEASE_ID: "42" }));
    expect(r2.code).toBe(1);
    expect(r2.stderr).toContain(".sha256 哈希不一致");

    state.shaContent = `sha256: ${exeSha}\n`;
    state.release = makeRelease({ body: `sha256: ${"f".repeat(64)}\n` });
    const r3 = await runCli(baseEnv({ RELEASE_ID: "42" }));
    expect(r3.code).toBe(1);
    expect(r3.stderr).toContain("body 首行哈希不一致");
  });
});
