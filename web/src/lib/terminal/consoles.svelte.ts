// SPDX-License-Identifier: AGPL-3.0-or-later
// The consoles of machines that are open here, each in a tab of the terminal. What a machine writes is not to be trusted: it is letters and
// colours here and nothing else. None of it is kept: it is gone with the tab.
import type { ITheme, Terminal } from "@xterm/xterm";
import { api } from "../api";
import { setTab, show } from "../frame.svelte";
import { sentence } from "../messages";

/** Why the server closed one. */
const WHY: Record<string, string> = {
  left: "Disconnected.",
  logged_out: "Closed: your sign-in has ended.",
  no_role: "Closed: you are no longer an administrator, and only they may open a console.",
  idle: "Closed: nobody typed for 15 minutes.",
  long: "Closed after eight hours.",
  slow: "Closed: this browser was too slow for what the machine wrote.",
  switched_off: "Closed: the console was switched off.",
  off: "Closed: the machine is off.",
  host: "Closed: its host does not answer.",
  restart: "Closed: uflosc was restarted.",
  refused: "It could not be opened after all.",
};
/** Then the rest of the page is no longer as it was, either. */
const RIGHTS = ["logged_out", "no_role"];
/** The server takes no more at once. */
const MOST = 64 * 1024;

const colour = (name: string) => getComputedStyle(document.documentElement).getPropertyValue(name).trim();
const theme = (): ITheme => ({
  background: colour("--bg"),
  foreground: colour("--fg"),
  cursor: colour("--accent"),
  cursorAccent: colour("--bg"),
  selectionBackground: `${colour("--accent")}55`,
  scrollbarSliderBackground: `${colour("--muted")}66`,
  scrollbarSliderHoverBackground: `${colour("--muted")}aa`,
  scrollbarSliderActiveBackground: colour("--muted"),
});

/** Nothing a machine writes does more than stand there: no titles, links, clipboard or colours of ours, and no question is answered. */
function quiet({ parser }: Terminal) {
  const ignored = () => true;
  for (const ident of [0, 1, 2, 4, 8, 9, 10, 11, 12, 52, 104, 110, 111, 112, 133, 777, 1337]) parser.registerOscHandler(ident, ignored);
  for (const id of [
    { final: "c" },
    { prefix: ">", final: "c" },
    { prefix: "=", final: "c" },
    { prefix: ">", final: "q" },
    { final: "n" },
    { prefix: "?", final: "n" },
    { final: "t" },
    { intermediates: "$", final: "p" },
    { prefix: "?", intermediates: "$", final: "p" },
  ])
    parser.registerCsiHandler(id, ignored);
  parser.registerDcsHandler({ intermediates: "$", final: "q" }, ignored);
  parser.registerDcsHandler({ intermediates: "+", final: "q" }, ignored);
}

export class Console {
  state = $state<"opening" | "open" | "closed">("closed");
  /** Why it is closed, or what did not work. */
  says = $state("");
  /** Whether the server closed it because of who is signed in. */
  barred = $state(false);
  /** As many letters as there is room for. */
  room = $state({ rows: 24, cols: 80 });
  /** What the machine was told. Until then it counts on 80 columns, and breaks its lines there. */
  told = $state({ rows: 0, cols: 80 });
  /** Whether somebody typed since it was opened: then a shell may be left behind. */
  typed = $state(false);
  /** What waits for the word that it may: leaving the shell behind as it is. */
  asks = $state<"" | "leave" | "end">("");
  /** What it is drawn in; it stays while another tab is in front. */
  readonly element = document.createElement("div");
  #terminal = $state.raw<Terminal>();
  /** How large a letter is, and on what screen that was measured. */
  #cell = { width: 0, height: 0, ratio: 0 };
  #socket?: WebSocket | undefined;
  #times = 0;
  #focus = false;
  /** Whether what comes in now was typed with a key, which has been sent then. */
  #key = false;

  constructor(
    /** The machine. */
    readonly vm: string,
  ) {}

  async connect() {
    if (this.state !== "closed") return;
    [this.state, this.says, this.barred, this.typed, this.asks] = ["opening", "", false, false, ""];
    const mine = ++this.#times;
    const old = () => mine !== this.#times;
    try {
      const terminal = (this.#terminal ??= await this.#make());
      if (old()) return;
      const { data, error } = await api.POST("/api/v1/vms/{id}/console", { params: { path: { id: this.vm } } });
      if (old()) return;
      if (!data) return this.#closed(sentence(error?.error ?? "the server gave no answer"));
      // What a program left behind that had the whole window; what was written before stays.
      if (terminal.buffer.active.type === "alternate") terminal.write("\x1b[?1049l");
      terminal.write("\x1b[!p");
      const at = `${location.origin.replace(/^http/, "ws")}/api/v1/vms/${encodeURIComponent(this.vm)}/console/stream`;
      const socket = (this.#socket = new WebSocket(`${at}?ticket=${encodeURIComponent(data.ticket)}`));
      socket.binaryType = "arraybuffer";
      socket.onopen = () => old() || ((this.state = "open"), this.focus());
      socket.onmessage = ({ data }) => old() || (data instanceof ArrayBuffer && terminal.write(new Uint8Array(data)));
      socket.onclose = ({ reason }) => {
        if (old()) return;
        this.barred = RIGHTS.includes(reason);
        this.#closed(WHY[reason] ?? (this.state === "open" ? "The connection was lost." : "It could not be connected."));
      };
    } catch {
      if (!old()) this.#closed("The server cannot be reached.");
    }
  }

  #closed(why: string) {
    this.#times++;
    [this.state, this.says, this.typed, this.#socket] = ["closed", why, false, undefined];
    // What was asked before it closed is done now.
    if (this.asks === "end") endConsole(this);
    this.asks = "";
  }

  async #make() {
    const [{ Terminal }] = await Promise.all([import("@xterm/xterm"), import("@xterm/xterm/css/xterm.css")]);
    const terminal = new Terminal({
      fontFamily: "ui-monospace, monospace",
      fontSize: 13,
      // Colours chosen for a black ground are read on a white one, too.
      minimumContrastRatio: 4.5,
      screenReaderMode: true,
      scrollback: 5000,
      theme: theme(),
    });
    quiet(terminal);
    terminal.attachCustomKeyEventHandler((event) => {
      this.#key = event.type !== "keyup";
      return !passes(event);
    });
    terminal.onRender(() => devicePixelRatio !== this.#cell.ratio && (this.#measure(terminal), this.fit()));
    terminal.onData((text) => this.type(text));
    terminal.onBinary((text) => this.#send(Uint8Array.from(text, (letter) => letter.charCodeAt(0))));
    return terminal;
  }

  type(text: string) {
    // That the window was left or entered is nobody's business in there.
    if (text !== "\x1b[I" && text !== "\x1b[O") this.#send(new TextEncoder().encode(text));
  }

  #send(bytes: Uint8Array<ArrayBuffer>) {
    if (this.state !== "open") return;
    this.says = bytes.length > MOST ? "That is too much at once: at most 64 KiB." : "";
    if (this.says) return;
    this.typed = true;
    this.#socket?.send(bytes);
  }

  /** Draws it, once what it is drawn in is in the page. */
  draw() {
    const terminal = this.#terminal;
    if (!terminal || !this.element.isConnected) return;
    if (!terminal.element) {
      terminal.open(this.element);
      this.#measure(terminal);
      // What comes without a key, such as from a list of signs or spoken: xterm.js leaves that out while it speaks to a screen reader.
      terminal.textarea!.addEventListener("input", (event) => {
        const { inputType, data } = event as InputEvent;
        if (inputType === "insertText" && data && !this.#key) this.type(data);
      });
    }
    this.fit();
    if (this.#focus) this.focus();
  }

  /** Only just after it was drawn: what it is resized to, xterm.js draws later where it was out of sight, and until then the sizes do not fit. */
  #measure(terminal: Terminal) {
    const { width, height } = this.element.querySelector(".xterm-screen")!.getBoundingClientRect();
    if (width && height) this.#cell = { width: width / terminal.cols, height: height / terminal.rows, ratio: devicePixelRatio };
  }

  /** Uses the room there is, but no wider than the machine knows. */
  fit() {
    const [terminal, { width, height }, { clientWidth, clientHeight }] = [this.#terminal, this.#cell, this.element];
    if (!terminal || !width || !clientWidth || !clientHeight) return;
    // Beside it is the bar to scroll with.
    const cols = Math.max(20, Math.floor((clientWidth - 15) / width));
    const rows = Math.max(2, Math.floor(clientHeight / height));
    if (cols !== this.room.cols || rows !== this.room.rows) this.room = { cols, rows };
    const wide = Math.min(cols, this.told.cols);
    if (wide !== terminal.cols || rows !== terminal.rows) terminal.resize(wide, rows);
  }

  /** Writes there what tells the machine how much room there is. Enter is left to who sits there: something else may run just now. */
  tell() {
    this.told = this.room;
    this.fit();
    this.type(`stty rows ${this.room.rows} cols ${this.room.cols}`);
    this.focus();
  }

  paint() {
    if (this.#terminal) this.#terminal.options.theme = theme();
  }

  focus() {
    this.#focus = !this.#terminal?.element;
    this.#terminal?.focus();
  }

  clear() {
    this.#terminal?.clear();
    this.focus();
  }

  /** What is marked, else all that stands there. */
  get text() {
    const terminal = this.#terminal;
    if (!terminal) return "";
    if (terminal.hasSelection()) return terminal.getSelection();
    const all = terminal.buffer.active;
    let text = "";
    for (let at = 0; at < all.length; at++) {
      const line = all.getLine(at)!;
      text += `${at && !line.isWrapped ? "\n" : ""}${line.translateToString(!all.getLine(at + 1)?.isWrapped)}`;
    }
    return text.trimEnd();
  }

  /** Disconnects, or takes the tab away; asks first where a shell may be left behind. */
  close(how: "leave" | "end", sure = false) {
    if (this.state === "open" && this.typed && !sure) {
      look(this);
      return void (this.asks = how);
    }
    this.#socket?.close(1000);
    if (this.state !== "closed") this.#closed("Disconnected.");
    if (how === "end") endConsole(this);
  }

  /** Nothing of it is left. */
  drop() {
    this.#times++;
    this.#socket?.close(1000);
    this.#terminal?.dispose();
    [this.#terminal, this.#socket, this.state] = [undefined, undefined, "closed"];
  }
}

const MAC = /Mac|iP/.test(navigator.platform);
/** What is for the page or the browser, and not for the machine. */
export const passes = ({ altKey, shiftKey, ctrlKey, metaKey, code }: KeyboardEvent) =>
  (altKey && shiftKey && !ctrlKey && /^Digit[1-4]$/.test(code)) || (ctrlKey && shiftKey && ["KeyC", "KeyV"].includes(code)) || (MAC && metaKey);

let all = $state.raw<Console[]>([]);
let current = $state.raw<Console | null>(null);

export const consoles = () => all;
/** The one in front; none: a terminal is. */
export const inFront = () => current;
/** Whether one was closed because of who is signed in. */
export const barred = () => all.some((one) => one.barred);
export const look = (one: Console | null) => (current = one);
/** Those somebody typed in: a shell may be left behind there. Before the page or the login goes, that is asked about. */
export const talking = () => all.filter(({ state, typed }) => state === "open" && typed);

/** Opens the console of a machine, or brings its tab to the front. */
export function openConsole(vm: string) {
  let one = all.find((other) => other.vm === vm);
  if (!one) all = [...all, (one = new Console(vm))];
  bring(one);
  void one.connect();
}

/** To the front, and the keys to it. */
export function bring(one: Console) {
  look(one);
  setTab("terminal");
  show("bottom");
  one.focus();
}

function endConsole(one: Console) {
  one.drop();
  all = all.filter((other) => other !== one);
  if (current === one) current = null;
}

/** Nothing of one login is there for the next. */
export function endConsoles() {
  for (const one of all) endConsole(one);
}
