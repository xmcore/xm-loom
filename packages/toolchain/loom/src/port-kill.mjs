import { execSync } from "child_process";

let treeCache = null;

/** 一次枚举进程树，供「Cursor 内置终端 / 外部终端」归属判断复用。 */
function loadWin32Tree() {
  if (treeCache) return treeCache;
  treeCache = new Map();
  if (process.platform !== "win32") return treeCache;
  try {
    const json = execSync(
      'powershell -NoProfile -Command "Get-CimInstance Win32_Process | Select-Object ProcessId,ParentProcessId,Name | ConvertTo-Json -Compress"',
      { encoding: "utf-8", timeout: 20000, maxBuffer: 64 * 1024 * 1024, windowsHide: true }
    ).trim();
    if (!json) return treeCache;
    const parsed = JSON.parse(json);
    for (const row of Array.isArray(parsed) ? parsed : [parsed]) {
      const pid = Number(row.ProcessId);
      if (!pid) continue;
      treeCache.set(pid, {
        ppid: Number(row.ParentProcessId) || 0,
        name: String(row.Name || ""),
      });
    }
  } catch {
    /* 枚举失败时退回旧的抢端口行为 */
  }
  return treeCache;
}

export function isCursorHostPid(pid) {
  const row = loadWin32Tree().get(Number(pid));
  return (row?.name || "").toLowerCase() === "cursor.exe";
}

/** 沿父进程向上看：祖先里有 Cursor.exe 则视为编辑器内置终端拉起的会话。 */
export function devRealmOf(pid) {
  const tree = loadWin32Tree();
  let current = Number(pid);
  const seen = new Set();
  for (let i = 0; i < 32 && current > 0 && !seen.has(current); i++) {
    seen.add(current);
    const row = tree.get(current);
    if (!row) break;
    if (row.name.toLowerCase() === "cursor.exe") return "cursor";
    current = row.ppid;
  }
  return "external";
}

export function takeoverRequested() {
  return process.env.XM_DEV_TAKEOVER === "1" || process.argv.includes("--takeover");
}

/** 本次启动若避开了 Cursor 占用的端口，子进程用这份映射改听新端口。 */
export function readDevPortShift(port) {
  const current = Number(port);
  if (!current) return current;
  const raw = process.env.XM_DEV_PORT_MAP;
  if (!raw) return current;
  try {
    const next = Number(JSON.parse(raw)[String(current)]);
    if (next > 0 && next <= 65535) return next;
  } catch {
    /* 映射损坏时沿用原端口 */
  }
  return current;
}

export function shiftDevUrl(url) {
  if (!url) return url;
  try {
    const parsed = new URL(url);
    const next = readDevPortShift(parsed.port);
    if (!next || String(next) === String(parsed.port)) return url;
    parsed.port = String(next);
    return parsed.toString();
  } catch {
    return url;
  }
}

/** Vite 开发端口是否因避让 Cursor/外部会话而改绑（需 --bypass-lock 允许同根目录双开） */
export function isDevPortShifted(port) {
  const n = Number(port);
  if (!n) return false;
  return readDevPortShift(n) !== n;
}

export function appendViteBypassLockFlag(command) {
  if (!command || /bypass-lock/.test(command)) return command;
  return `${command} -- --bypass-lock`;
}

/**
 * 不结束另一侧开发会话，避免外部 `pnpm dev` 把 Cursor 内置终端里的产品打死并触发编辑器重载。
 * 返回 null 表示可以结束；cursor-host 表示目标就是 Cursor 本身；other-realm 表示跨会话。
 */
export function killBlockReason(pid) {
  const n = Number(pid);
  if (!n) return null;
  if (isCursorHostPid(n)) return "cursor-host";
  if (takeoverRequested()) return null;
  if (process.platform !== "win32") return null;
  if (devRealmOf(process.pid) !== devRealmOf(n)) return "other-realm";
  return null;
}

/**
 * Windows 下终结进程：taskkill 在部分环境（Volta node / 残留 cmd 子树）会 Access denied，
 * 回退 Stop-Process，必要时先结束父进程再重试。绝不结束 Cursor.exe，默认也不跨会话抢端口。
 */
export function forceKillPid(pid) {
  const n = Number(pid);
  if (!n || n === process.pid) return false;
  if (killBlockReason(n)) return false;
  if (process.platform !== "win32") {
    try {
      execSync(`kill -9 ${n}`, { stdio: "ignore", timeout: 5000 });
      return true;
    } catch {
      return false;
    }
  }

  const tryTaskkill = () => {
    execSync(`taskkill /PID ${n} /F`, { stdio: "ignore", timeout: 5000 });
  };
  const tryTaskkillTree = () => {
    execSync(`taskkill /PID ${n} /F /T`, { stdio: "ignore", timeout: 5000 });
  };
  const tryStopProcess = () => {
    execSync(
      `powershell -NoProfile -Command "Stop-Process -Id ${n} -Force -ErrorAction Stop"`,
      { stdio: "ignore", timeout: 8000 }
    );
  };

  for (const run of [tryTaskkill, tryTaskkillTree, tryStopProcess]) {
    try {
      run();
      return true;
    } catch {
      /* next */
    }
  }

  try {
    const ppid = parseInt(
      execSync(
        `powershell -NoProfile -Command "(Get-CimInstance Win32_Process -Filter 'ProcessId=${n}').ParentProcessId"`,
        { encoding: "utf-8", timeout: 5000 }
      ).trim(),
      10
    );
    if (ppid > 0 && ppid !== process.pid && !killBlockReason(ppid)) {
      forceKillPid(ppid);
      for (const run of [tryTaskkill, tryTaskkillTree, tryStopProcess]) {
        try {
          run();
          return true;
        } catch {
          /* next */
        }
      }
      return false;
    }
  } catch {
    /* ignore */
  }
  return false;
}

/** 收集 Windows 上监听指定 TCP 端口的 PID */
export function collectListeningPids(port, { exclude = [] } = {}) {
  if (process.platform !== "win32") return [];
  const skip = new Set([String(process.pid), String(process.ppid), ...exclude.map(String)]);
  try {
    const output = execSync("netstat -ano", { encoding: "utf-8", timeout: 8000 });
    const pids = new Set();
    for (const line of output.split("\n")) {
      const parts = line.trim().split(/\s+/);
      if (parts.length < 5) continue;
      const [proto, localAddr, , state, pid] = parts;
      if (proto !== "TCP" && proto !== "UDP") continue;
      if (!localAddr.endsWith(`:${port}`) && !localAddr.endsWith(`[::]:${port}`)) continue;
      if (proto === "TCP" && state !== "LISTENING") continue;
      if (pid && pid !== "0" && !skip.has(pid)) pids.add(parseInt(pid, 10));
    }
    return [...pids];
  } catch {
    return [];
  }
}

export function isPortListening(port) {
  return collectListeningPids(port).length > 0;
}

/** Windows 11+ 已移除 wmic，统一用 CIM 枚举进程 */
export function listWin32Processes(imageName) {
  if (process.platform !== "win32") return [];
  const escaped = String(imageName).replace(/'/g, "''");
  try {
    const json = execSync(
      `powershell -NoProfile -Command "Get-CimInstance Win32_Process -Filter \\"Name='${escaped}'\\" | Select-Object ProcessId, CommandLine | ConvertTo-Json -Compress"`,
      { encoding: "utf-8", timeout: 15000 }
    ).trim();
    if (!json) return [];
    const parsed = JSON.parse(json);
    const rows = Array.isArray(parsed) ? parsed : [parsed];
    return rows
      .map((r) => ({
        pid: Number(r.ProcessId),
        commandLine: r.CommandLine || "",
      }))
      .filter((r) => r.pid > 0);
  } catch {
    return [];
  }
}

function sleepMs(ms) {
  if (ms <= 0) return;
  try {
    execSync(`powershell -NoProfile -Command "Start-Sleep -Milliseconds ${ms}"`, {
      stdio: "ignore",
      timeout: ms + 5000,
    });
  } catch {
    /* ignore */
  }
}

/** 释放端口：多轮杀进程并重试，避免 LISTENING 句柄延迟回收 */
export function releaseListeningPort(port, { exclude = [], retries = 4, delayMs = 450 } = {}) {
  const skip = [String(process.pid), String(process.ppid), ...exclude.map(String)];
  for (let attempt = 0; attempt < retries; attempt++) {
    const pids = collectListeningPids(port, { exclude: skip });
    if (!pids.length) return true;
    const killable = pids.filter((pid) => !killBlockReason(pid));
    if (!killable.length) return false;
    for (const pid of killable) forceKillPid(pid);
    if (attempt < retries - 1) sleepMs(delayMs);
    if (!isPortListening(port)) return true;
  }
  return !isPortListening(port);
}