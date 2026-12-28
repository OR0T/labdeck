import { test as base, expect, type Page } from "@playwright/test";
import { execFileSync, spawn, type ChildProcess } from "node:child_process";
import { appendFileSync, existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, statSync, symlinkSync, utimesSync, writeFileSync } from "node:fs";
import { connect, createServer, type AddressInfo, type Server } from "node:net";
import { homedir, tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
// The debug build reads web/dist from disk, so a web rebuild is enough between runs.
// A benchmark compares builds by naming the one to run.
export const BINARY = process.env.LABDECK_E2E_BINARY ?? resolve(here, "../../target/debug/labdeck");
// Anywhere else labdeck takes itself for an installed one, and every test downloads and starts Sunlight.
if (!BINARY.split("/").includes("target")) throw new Error(`${BINARY}: put the program in a folder named target`);
const TMUX = process.env.LABDECK_TMUX ?? join(homedir(), ".local/bin/tmux");
export const PASSWORD = "correct horse 1!";
let counter = 0;

export function freePort(): Promise<number> {
  return new Promise((done, fail) => {
    const server = createServer();
    server.on("error", fail);
    server.listen(0, "127.0.0.1", () => {
      const { port } = server.address() as { port: number };
      server.close(() => done(port));
    });
  });
}

/** Leaves the device key a sign-in made beside the page where the page keeps it, as the sign-in
 *  screen does. Once per sign-in: a key the page is given later by signing in itself stays. */
async function keep(page: Page, origin: string, key: string) {
  const given = `${Date.now()}-${Math.random()}`;
  await page.context().addInitScript(
    ([origin, key, given]) => {
      if (location.origin !== origin || localStorage.getItem("labdeck.e2e-key-given") === given) return;
      localStorage.setItem("labdeck.device-key", JSON.stringify(key));
      localStorage.setItem("labdeck.e2e-key-given", given);
    },
    [origin, key, given],
  );
}

/** The key the page keeps for its device, as a header for a request made beside the page. */
export async function keyHeader(page: Page): Promise<Record<string, string>> {
  return { "x-labdeck-key": await page.evaluate(() => JSON.parse(localStorage.getItem("labdeck.device-key") ?? '""') as string) };
}

/** The server under another port of this device, as the Mac app has it where 8770 is taken: the
 *  port in the request's own headers is put right, as the app's proxy does. */
export async function otherPort(real: number): Promise<Server> {
  const server = createServer((client) => {
    const own = (server.address() as AddressInfo).port;
    const upstream = connect(real, "127.0.0.1");
    let head: string | null = "";
    client.on("data", (data) => {
      if (head === null) return void upstream.write(data);
      head += data.toString("latin1");
      const end = head.indexOf("\r\n\r\n");
      if (end < 0) return;
      const lines = head.slice(0, end).split("\r\n");
      const upgrade = lines.some((line) => /^upgrade:/i.test(line));
      const sent = lines
        .filter((line) => upgrade || !/^connection:/i.test(line))
        .map((line) => (/^(host|origin|referer):/i.test(line) ? line.replace(`:${own}`, `:${real}`) : line));
      if (!upgrade) sent.push("Connection: close");
      upstream.write(Buffer.from(sent.join("\r\n") + head.slice(end), "latin1"));
      head = null;
    });
    upstream.on("data", (data) => client.write(data));
    upstream.on("end", () => client.end());
    client.on("end", () => upstream.end());
    client.on("error", () => upstream.destroy());
    upstream.on("error", () => client.destroy());
  });
  await new Promise<void>((ready) => server.listen(0, "127.0.0.1", ready));
  return server;
}

/** One labdeck server with its own tmux server and made-up Claude Code files. */
export class Lab {
  readonly dir = mkdtempSync(join(tmpdir(), "labdeck-e2e-"));
  readonly socket = `labdeck-e2e-${process.pid}-${counter++}`;
  port = 0;
  /** More of the server's environment, for a test that needs it. */
  env: Record<string, string> = {};
  private server?: ChildProcess;

  get url() {
    return `http://localhost:${this.port}`;
  }
  get claudeDir() {
    return join(this.dir, "claude");
  }
  get home() {
    return join(this.dir, "home");
  }
  get procDir() {
    return join(this.dir, "proc");
  }

  /** Runs a tmux command on the private server and returns what it printed. */
  tmux(...args: string[]): string {
    const env = { ...process.env };
    delete env.TMUX;
    // Run inside a session labdeck made, the private tmux would otherwise pass it on.
    delete env.CLAUDE_CODE_FORCE_TERMINAL_IMAGES;
    return execFileSync(TMUX, ["-L", this.socket, "-f", "/dev/null", ...args], { env, encoding: "utf8" }).trimEnd();
  }

  screen(target: string): string {
    return this.tmux("capture-pane", "-p", "-t", target);
  }

  async start(): Promise<void> {
    const given = this.port;
    this.port ||= await freePort();
    mkdirSync(this.claudeDir, { recursive: true });
    mkdirSync(this.procDir, { recursive: true });
    mkdirSync(this.home, { recursive: true });
    this.server = spawn(
      BINARY,
      [
        "serve", "--port", String(this.port), "--tmux", TMUX, "--tmux-socket", this.socket,
        "--state-dir", join(this.dir, "state"), "--claude-dir", this.claudeDir, "--proc-dir", this.procDir, "--pods-dir", join(this.dir, "pods"),
      ],
      // Its own home, so the file browser never starts in the real one.
      { stdio: "ignore", env: { ...process.env, HOME: this.home, LABDECK_PAPERS: join(this.home, "papers"), LABDECK_NVIDIA_SMI: this.fakeSmi(), LABDECK_AGY: "", LABDECK_GETENT: "", LABDECK_CLOUDFLARED: this.fakeTunnel(), ...this.env } },
    );
    for (let attempt = 0; attempt < 100; attempt++) {
      try {
        // Another test may have taken the port since it was found free, and its server answers here.
        const { instance } = (await (await fetch(`${this.url}/api/health`)).json()) as { instance: string };
        if (instance === readFileSync(join(this.dir, "state", "instance-id"), "utf8").trim()) return;
      } catch {
        // not listening yet
      }
      if (this.server.exitCode !== null && !given) {
        this.port = 0;
        return this.start();
      }
      await new Promise((r) => setTimeout(r, 50));
    }
    throw new Error("labdeck did not start");
  }

  /** The labdeck server's process id. */
  serverPid(): number {
    return this.server!.pid!;
  }

  stopServer() {
    this.server?.kill("SIGKILL");
    this.server = undefined;
  }

  /** Starts the server again with the setting that lists pages other accounts share. */
  async listShared() {
    mkdirSync(join(this.home, ".config/labdeck"), { recursive: true });
    writeFileSync(join(this.home, ".config/labdeck/config.toml"), "shared_pages = true\n");
    this.stopServer();
    await this.start();
  }

  setupCode(): string {
    const out = execFileSync(BINARY, ["setup-code", "--state-dir", join(this.dir, "state")], { encoding: "utf8" });
    return out.split("\n")[0].replace("Setup code: ", "").trim();
  }

  /** Sets the password and leaves the page's browser signed in. */
  async signIn(page: Page) {
    const response = await page.request.post(`${this.url}/api/auth/setup`, {
      data: { code: this.setupCode(), password: PASSWORD, remember: true },
    });
    expect(response.status()).toBe(204);
    await keep(page, this.url, response.headers()["x-labdeck-key"]);
  }

  /** The app under the name that makes it one site with the tools it relays. */
  get oneSite() {
    return `http://labdeck.localhost:${this.port}`;
  }

  /** Signs the page in under that name as well; the password is already set. */
  async signInOneSite(page: Page) {
    const response = await page.request.post(`${this.oneSite}/api/auth/login`, { data: { password: PASSWORD, remember: true } });
    expect(response.status()).toBe(204);
    await keep(page, this.oneSite, response.headers()["x-labdeck-key"]);
  }

  /** A stand-in for nvidia-smi that prints the files next to it; with empty files the machine has no GPU. */
  /** A stand-in for cloudflared: says the name it was given, and stays until it is stopped. */
  private fakeTunnel(): string {
    const script = join(this.dir, "cloudflared");
    writeFileSync(script, "#!/bin/sh\nsleep 0.3\necho 'INF |  https://made-up-for-tests.trycloudflare.com  |' >&2\nexec sleep 1000\n", { mode: 0o755 });
    return script;
  }

  private fakeSmi(): string {
    const dir = join(this.dir, "smi");
    const script = join(dir, "nvidia-smi");
    if (!existsSync(script)) {
      mkdirSync(dir, { recursive: true });
      writeFileSync(join(dir, "gpus"), "");
      writeFileSync(join(dir, "apps"), "");
      writeFileSync(script, '#!/bin/sh\ncase "$1" in --query-gpu=*) cat "$(dirname "$0")/gpus";; *) cat "$(dirname "$0")/apps";; esac\n', { mode: 0o755 });
    }
    return script;
  }

  /** What the made-up nvidia-smi answers: rows of GPUs, and rows of processes on them. */
  gpus(gpus: string, apps = "") {
    writeFileSync(join(this.dir, "smi", "gpus"), gpus);
    writeFileSync(join(this.dir, "smi", "apps"), apps);
  }

  /** Writes a file of the made-up home folder. */
  /** What the lab's monitor last scanned of a cloud pod. */
  pod(file: string, scan: unknown) {
    mkdirSync(join(this.dir, "pods"), { recursive: true });
    writeFileSync(join(this.dir, "pods", file), JSON.stringify(scan));
  }

  inHome(name: string, text: string) {
    mkdirSync(dirname(join(this.home, name)), { recursive: true });
    writeFileSync(join(this.home, name), text);
  }

  /** Writes a file of the made-up /proc. */
  proc(name: string, text: string) {
    writeFileSync(join(this.procDir, name), text);
  }

  /** Machine-wide CPU counters for two cores. */
  cpu(user: number, system: number, idle: number) {
    this.proc("stat", `cpu  ${user} 0 ${system} ${idle} 0 0 0 0 0 0\ncpu0 1 0 1 1 0 0 0 0 0 0\ncpu1 1 0 1 1 0 0 0 0 0 0\nbtime 1700000000\n`);
  }

  /** A process in the made-up /proc. */
  process(p: { pid: number; comm?: string; group?: number; session?: number; foreground?: number; ticks?: number; start?: number; pages?: number; uid?: number; command?: string[] }) {
    const dir = join(this.procDir, String(p.pid));
    mkdirSync(dir, { recursive: true });
    const comm = p.comm ?? "work";
    const uid = p.uid ?? process.getuid!();
    writeFileSync(
      join(dir, "stat"),
      `${p.pid} (${comm}) S 1 ${p.group ?? p.pid} ${p.session ?? p.pid} 34816 ${p.foreground ?? 0} 0 0 0 0 0 ${p.ticks ?? 0} 0 0 0 20 0 1 0 ${p.start ?? 100} 1000000 ${p.pages ?? 10} 0 0\n`,
    );
    writeFileSync(join(dir, "status"), `Name:\t${comm}\nUid:\t${uid}\t${uid}\t${uid}\t${uid}\n`);
    writeFileSync(join(dir, "cmdline"), (p.command ?? [comm]).map((part) => `${part}\0`).join(""));
  }

  /** A review server (tex-mcp or html-mcp) of mine, listening on a loopback port. */
  review(pid: number, comm: "tex-mcp" | "html-mcp" | "sunlight" | "sunlight-server" | "datadeck", port: number, uid = process.getuid!()) {
    this.process({ pid, comm, uid });
    const inode = 5000 + pid;
    mkdirSync(join(this.procDir, String(pid), "fd"), { recursive: true });
    symlinkSync(`socket:[${inode}]`, join(this.procDir, String(pid), "fd", "3"));
    mkdirSync(join(this.procDir, "net"), { recursive: true });
    const hex = port.toString(16).toUpperCase().padStart(4, "0");
    appendFileSync(
      join(this.procDir, "net", "tcp"),
      `   0: 0100007F:${hex} 00000000:0000 0A 00000000:00000000 00:00000000 00000000  ${uid}        0 ${inode} 1 0000000000000000 100 0 0 10 0\n`,
    );
  }

  /** The process ends. */
  endProcess(pid: number) {
    rmSync(join(this.procDir, String(pid)), { recursive: true, force: true });
  }

  /** What a process runs in the background: a shell for each of the commands, as Claude Code begins one. */
  shells(pid: number, commands: string[]) {
    const children = commands.map((command, at) => {
      const child = join(this.procDir, String(9001 + at));
      mkdirSync(child, { recursive: true });
      writeFileSync(join(child, "comm"), "bash\n");
      writeFileSync(join(child, "cmdline"), `/bin/bash\0-c\0eval '${command}' < /dev/null\0`);
      return 9001 + at;
    });
    mkdirSync(join(this.procDir, String(pid), "task", String(pid)), { recursive: true });
    writeFileSync(join(this.procDir, String(pid), "task", String(pid), "children"), children.join(" "));
  }

  /** Pretends Claude Code runs in a pane; returns the transcript path to append to. */
  claude(target: string, options: { pid?: number; status?: string; waitingFor?: string; session?: string } = {}): string {
    const pid = options.pid ?? 4242;
    const [panePid, tty] = this.tmux("display-message", "-p", "-t", target, "#{pane_pid} #{pane_tty}").split(" ");
    const start = 700000 + pid;
    mkdirSync(join(this.procDir, String(pid)), { recursive: true });
    writeFileSync(
      join(this.procDir, String(pid), "stat"),
      `${pid} (claude) S ${panePid} ${pid} ${pid} ${statSync(tty).rdev} ${pid} 4194304 1 0 0 0 0 0 0 0 20 0 1 0 ${start} 1000 100 0\n`,
    );
    const cwd = "/work/proj";
    const session = options.session ?? `sess-${pid}`;
    mkdirSync(join(this.claudeDir, "sessions"), { recursive: true });
    writeFileSync(
      join(this.claudeDir, "sessions", `${pid}.json`),
      JSON.stringify({ pid, sessionId: session, cwd, procStart: String(start), status: options.status ?? "busy", waitingFor: options.waitingFor }),
    );
    const project = join(this.claudeDir, "projects", cwd.replace(/[^A-Za-z0-9]/g, "-"));
    mkdirSync(project, { recursive: true });
    const transcript = join(project, `${session}.jsonl`);
    appendFileSync(transcript, "");
    return transcript;
  }

  cleanup() {
    this.stopServer();
    try {
      this.tmux("kill-server");
    } catch {
      // no tmux server was started
    }
    rmSync(this.dir, { recursive: true, force: true });
  }
}

let line = 0;
function record(kind: "user" | "assistant", content: unknown) {
  line += 1;
  return JSON.stringify({
    type: kind,
    uuid: `${kind[0]}${line}`,
    timestamp: new Date().toISOString(),
    isSidechain: false,
    message: { role: kind, content },
  });
}

/** Lines for a made-up transcript. */
export const say = {
  user: (text: string) => record("user", text),
  assistant: (text: string) => record("assistant", [{ type: "text", text }]),
  thinking: (text: string) => record("assistant", [{ type: "thinking", thinking: text }]),
  tool: (id: string, name: string, input: unknown) => record("assistant", [{ type: "tool_use", id, name, input }]),
  result: (id: string, text: string, error = false) =>
    record("user", [{ type: "tool_result", tool_use_id: id, content: text, is_error: error }]),
  /** The answer to a question, with the answers Claude Code keeps beside it. */
  answer: (id: string, answers: Record<string, string>) => {
    const answered = JSON.parse(record("user", [{ type: "tool_result", tool_use_id: id, content: "Your questions have been answered." }]));
    return JSON.stringify({ ...answered, toolUseResult: { questions: [], answers } });
  },
  question: (id: string, text: string, options: string[]) =>
    record("assistant", [
      {
        type: "tool_use",
        id,
        name: "AskUserQuestion",
        input: { questions: [{ question: text, options: options.map((label) => ({ label, description: `${label} 설명` })) }] },
      },
    ]),
};

export function append(path: string, ...lines: string[]) {
  appendFileSync(path, lines.map((l) => `${l}\n`).join(""));
}

/** Makes a transcript look untouched for a while, so a finished turn counts as done. */
export function age(path: string, seconds: number) {
  const then = new Date(Date.now() - seconds * 1000);
  utimesSync(path, then, then);
}

export const test = base.extend<{ lab: Lab; signedIn: Page }>({
  lab: async ({}, use) => {
    const lab = new Lab();
    // A named window, so tmux does not rename it after the test has looked at it.
    lab.tmux("new-session", "-d", "-s", "main", "-n", "shell", "-x", "100", "-y", "30", "/bin/sh");
    lab.tmux("set-option", "-g", "default-shell", "/bin/sh");
    await lab.start();
    await use(lab);
    lab.cleanup();
  },
  /** A page that is already signed in and showing the app. */
  signedIn: async ({ lab, page }, use) => {
    // The side menu, unless a test asks for the desktop: most screens are tested in it.
    await page.addInitScript(() => localStorage.getItem("labdeck.layout") ?? localStorage.setItem("labdeck.layout", '"classic"'));
    // The keys and the line under the terminal on a wide screen too: the tests type into that line.
    await page.addInitScript(() => localStorage.getItem("labdeck.term.tools") ?? localStorage.setItem("labdeck.term.tools", '"show"'));
    await lab.signIn(page);
    await page.goto(lab.url);
    await use(page);
  },
});

export { expect };
