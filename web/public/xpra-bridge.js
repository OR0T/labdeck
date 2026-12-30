// Bridge injected by labdeck's relay into xpra-html5's index.html.
// Handles: labdeck theme ground, Retina HiDPI sizing, parent window list sync,
// KO/EN keyboard layout & Cmd-as-Ctrl toggling, Hangul IME commit via clipboard fallback,
// bidirectional clipboard mirror, and iPad touch gestures (tap, drag, two-finger scroll,
// long-press right-click, and on-screen keyboard), telling the server when the owner's hands are on
// the programs (an agent in the workspace then waits), and telling labdeck's page when the
// connection ends, which then says so and connects again.
(function () {
  if (window.parent === window) return;

  var startTs = performance.now();
  var firstPaintSent = false;
  var lastWindowsJson = "";
  var lastClipText = "";
  var parentOrigin = "*";
  /** Which of its tries to connect labdeck's page made this frame for. */
  var attempt = new URLSearchParams(window.location.search).get("labdeck_try");
  try {
    if (document.referrer) parentOrigin = new URL(document.referrer).origin;
  } catch (e) {
    parentOrigin = "*";
  }

  function post(payload) {
    try {
      window.parent.postMessage(payload, parentOrigin);
    } catch (e) {
      // ignore if parent navigated away
    }
  }

  var HANDS_MS = 250;
  // The pointer passing over the page is not the owner working in it; moving about in it is.
  var MOVING_MS = 300;
  var handsAt = -Infinity;
  var movingSince = 0;
  var movedAt = -Infinity;

  function hands() {
    var now = performance.now();
    if (now - handsAt < HANDS_MS) return;
    handsAt = now;
    fetch("/__labdeck/hands", { method: "POST", keepalive: true }).catch(function () {});
  }

  ["pointerdown", "pointerup", "keydown", "keyup", "wheel", "touchstart", "touchmove", "touchend"].forEach(function (name) {
    window.addEventListener(name, hands, { capture: true, passive: true });
  });
  window.addEventListener("pointermove", function (e) {
    var now = performance.now();
    if (now - movedAt > HANDS_MS) movingSince = now;
    movedAt = now;
    if (e.buttons || now - movingSince >= MOVING_MS) hands();
  }, { capture: true, passive: true });

  // Inject clean labdeck chrome overrides immediately so xpra's default wallpaper/floating menu never flashes.
  var style = document.createElement("style");
  style.textContent = [
    "html, body, #screen {",
    "  margin: 0 !important;",
    "  padding: 0 !important;",
    "  width: 100%;",
    "  height: 100%;",
    "  overflow: hidden !important;",
    "  background: var(--labdeck-xpra-bg, #131c35) !important;",
    "  touch-action: none;",
    // A drag is the programs'. One begun beside a window marked the windows' titles and pictures blue.
    "  -webkit-user-select: none;",
    "  user-select: none;",
    "}",
    "input, textarea { -webkit-user-select: text; user-select: text; }",
    "#float_menu, .Menu, #open_windows_list, #progress, #login-overlay { display: none !important; }",
    // xpra's icon is as tall as the title bar and its title is at the top of it.
    ".windowtitle { line-height: 30px; font-size: 13px; padding: 0 48px 0 0; margin-left: 4px; }",
    "img.windowicon { width: 18px; height: 18px; left: 8px; top: 6px; }",
    "div.window { box-shadow: 0 8px 28px rgba(0, 0, 0, 0.35); }",
    "div.window canvas { image-rendering: -webkit-optimize-contrast; image-rendering: crisp-edges; }",
    "#labdeck-ime {",
    "  position: fixed;",
    "  left: 0;",
    "  top: 0;",
    "  width: 1px;",
    "  height: 1px;",
    "  opacity: 0;",
    "  z-index: 2147483647;",
    "  resize: none;",
    "  overflow: hidden;",
    "  white-space: nowrap;",
    "  pointer-events: none;",
    "  font-size: 16px;",
    "  line-height: 20px;",
    "  border: 0;",
    "  outline: 0;",
    "  padding: 0;",
    "}",
    // A syllable on its way shows where the last click was: the program sees it only when it is done.
    "#labdeck-ime.composing {",
    "  width: 12em;",
    "  height: 24px;",
    "  padding: 1px 4px;",
    "  opacity: 1;",
    "  background: #fff;",
    "  color: #111;",
    "}"
  ].join("\n");
  (document.head || document.documentElement).appendChild(style);

  // A window whose program gives no icon has none, rather than the browser's mark of a broken picture.
  function icon(e) {
    var image = e.target;
    if (image && image.classList && image.classList.contains("windowicon")) image.style.visibility = e.type === "load" ? "" : "hidden";
  }
  document.addEventListener("load", icon, true);
  document.addEventListener("error", icon, true);

  function setDpiFromScale() {
    var dpiEl = document.getElementById("dpi");
    if (!dpiEl) return;
    var params = new URLSearchParams(window.location.search);
    var overrideW = parseFloat(params.get("override_width") || "");
    var scale = overrideW > 0 && window.innerWidth > 0 ? overrideW / window.innerWidth : 1;
    var px = Math.max(96, Math.round(96 * scale));
    dpiEl.style.width = px + "px";
    dpiEl.style.height = px + "px";
  }

  function getClient() {
    return window.client || null;
  }

  function isTerminalWindow(client, wid) {
    if (!client || !client.id_to_window) return false;
    var win = client.id_to_window[wid];
    if (!win || !win.metadata) return false;
    var cls = String(win.metadata["class-instance"] || win.metadata.title || "").toLowerCase();
    return cls.indexOf("xterm") !== -1 || cls.indexOf("urxvt") !== -1 || cls.indexOf("terminal") !== -1;
  }

  function sendKeyPair(client, wid, keyname, keyval, str, modifiers) {
    if (!client || !client.connected) return;
    var mods = modifiers || [];
    // Follow the installed HTML client's wire format, including when it is packaged separately.
    function send(pressed, keys) {
      if (typeof PACKET_TYPES !== "undefined" && PACKET_TYPES.keyboard_event === "keyboard-event") {
        client.send(["keyboard-event", wid, keyname, pressed, { modifiers: keys, keyval: keyval, string: str, keycode: 0, group: 0 }]);
      } else {
        client.send(["key-action", wid, keyname, pressed, keys, keyval, str, 0, 0]);
      }
    }
    send(true, mods);
    send(false, mods);
    // xpra keeps the modifiers of the last packet down until the next one: this one, of a key that is up, lets go of them.
    if (mods.length) send(false, []);
  }

  // Text that no key types is pasted, which takes the program a moment. What is typed or clicked
  // meanwhile waits here, so that it does not come before the text, and more text goes with the next paste.
  var PASTE_MS = 45;
  var PASTED_MS = 200;
  var waiting = [];
  var pasting = false;
  var pendingPaste = null;

  function samePasteTarget(client, wid, text) {
    return client === getClient() && client.connected && client.id_to_window && client.id_to_window[wid] &&
      wid === (client.focused_wid || client.topwindow) && text === client.clipboard_buffer;
  }

  function sendWaiting() {
    while (!pasting && waiting.length) {
      var next = waiting.shift();
      if (next.packet) {
        next.send();
        continue;
      }
      while (waiting.length && waiting[0].wid === next.wid && waiting[0].text) next.text += waiting.shift().text;
      pasting = true;
      pushClipboardToX11(getClient(), next.text, next.wid);
      setTimeout(function () {
        pendingPaste = null;
        pasting = false;
        sendWaiting();
      }, PASTED_MS);
    }
  }

  // xpra's own page goes to its connect form when the connection ends. Here labdeck's page is told.
  // A page that is not laid out (its window is put away) tells no size: the programs would move.
  function patchClient() {
    if (typeof XpraClient === "undefined") return;
    var proto = XpraClient.prototype;
    var connect = proto.connect;
    var resized = proto._screen_resized;
    var send = proto.send;
    var caps = proto._get_clipboard_caps;
    var token = proto._process_clipboard_token;
    var request = proto._process_clipboard_request;
    var over = false;
    proto.connect = function () {
      // labdeck's page connects again itself: it knows whether another page took the display.
      this.reconnect = false;
      this.reconnect_count = 0;
      this.callback_close = function (reason) {
        if (over) return;
        over = true;
        pendingPaste = null;
        post({ type: "labdeck-xpra-closed", attempt: attempt, reason: String(reason || "") });
      };
      return connect.apply(this, arguments);
    };
    // xpra's page leaves PRIMARY out where the browser has a clipboard, and terminals paste from it.
    // What is merely marked in a program does not come to the owner's clipboard.
    proto._get_clipboard_caps = function () {
      var told = caps.apply(this, arguments);
      told.selections = ["CLIPBOARD", "PRIMARY"];
      return told;
    };
    proto._process_clipboard_token = function (packet) {
      if (pendingPaste && packet[1] === pendingPaste.selection) pendingPaste = null;
      if (packet[1] === "CLIPBOARD") return token.apply(this, arguments);
    };
    // When the agent just used the X selection, xpra can ask for the data
    // again after Ctrl+V. An IME commit is not on the browser's clipboard.
    if (typeof request === "function") {
      proto._process_clipboard_request = function (packet) {
        var paste = pendingPaste;
        if (paste && paste.client === this && performance.now() < paste.until &&
            packet[2] === paste.selection && (packet[3] === "UTF8_STRING" || packet[3] === "text/plain") &&
            samePasteTarget(this, paste.wid, paste.text) && typeof this.send_clipboard_string === "function") {
          try {
            return this.send_clipboard_string(packet[1], packet[2], paste.text, packet[3]);
          } catch (e) {
            return pasteFailed();
          }
        }
        return request.apply(this, arguments);
      };
    }
    proto._screen_resized = function () {
      if (this.container.clientWidth && this.container.clientHeight) return resized.apply(this, arguments);
    };
    proto.send = function (packet) {
      var client = this;
      var args = arguments;
      var act = function () {
        return send.apply(client, args);
      };
      if (!pasting || !packet || !/^(key-action|button-action|keyboard-event|pointer-button)$/.test(packet[0])) return act();
      waiting.push({ packet: true, send: act });
    };
  }

  function pasteFailed() {
    // In particular, do not replay Return after a failed paste into a terminal.
    pendingPaste = null;
    waiting.length = 0;
    post({ type: "labdeck-xpra-paste-failed" });
  }

  /** Puts text on the programs' clipboard, and with `wid` pastes it into that window. */
  function pushClipboardToX11(client, text, wid) {
    pendingPaste = null;
    if (!client || !client.connected || typeof text !== "string") return pasteFailed();
    try {
      // CLIPBOARD for Ctrl+V, and PRIMARY for X11 terminals (Shift+Insert).
      var data = new TextEncoder().encode(text);
      ["CLIPBOARD", "PRIMARY"].forEach(function (selection) {
        if (typeof PACKET_TYPES !== "undefined" && PACKET_TYPES.clipboard_data === "clipboard-data") {
          client.send(["clipboard-data", selection, {
            targets: ["UTF8_STRING", "text/plain"],
            data: { UTF8_STRING: ["UTF8_STRING", 8, "bytes", data], "text/plain": ["text/plain", 8, "bytes", data] },
            claim: true, greedy: selection === "CLIPBOARD", synchronous: true
          }]);
          return;
        }
        var targets = ["UTF8_STRING", "TEXT", "STRING", "text/plain"];
        client.send(["clipboard-token", selection, targets, "UTF8_STRING", "UTF8_STRING", 8, "bytes", data, true, selection === "CLIPBOARD", true]);
      });
      // Only mirror a paste we actually handed to the client.
      client.clipboard_buffer = lastClipText = text;
      client.clipboard_datatype = "text/plain";
    } catch (e) {
      return pasteFailed();
    }
    if (wid) {
      setTimeout(function () {
        var own = pasting;
        pasting = false;
        try {
          if (!samePasteTarget(client, wid, text)) return pasteFailed();
          var terminal = isTerminalWindow(client, wid);
          pendingPaste = {
            client: client, wid: wid, text: text, selection: terminal ? "PRIMARY" : "CLIPBOARD",
            until: performance.now() + PASTED_MS
          };
          if (terminal) {
            sendKeyPair(client, wid, "Insert", 0xff63, "", ["shift"]);
          } else {
            sendKeyPair(client, wid, "v", 118, "v", ["control"]);
          }
        } catch (e) {
          pasteFailed();
        } finally {
          pasting = own;
        }
      }, PASTE_MS);
    }
  }

  function pasteText(client, text) {
    var wid = client && client.connected && (client.focused_wid || client.topwindow);
    if (!text) return;
    if (!wid) return pasteFailed();
    // Xpra sends ordinary keys on a timer. Drain only the keys already typed,
    // before this paste joins the queue. Later keys must stay behind the paste.
    try {
      if (typeof client.send_key_packets === "function") {
        client.send_key_packets();
      } else if (Array.isArray(client.key_packets)) {
        // Older HTML clients drain the same queue inline in the timer.
        while (client.key_packets.length) {
          client.last_key_packet = client.key_packets.shift();
          client.send(client.last_key_packet);
        }
      }
    } catch (e) {
      return pasteFailed();
    }
    waiting.push({ text: text, wid: wid });
    sendWaiting();
  }

  function sendTextToClient(client, text) {
    if (!client || !client.connected || !text) return;
    var wid = client.focused_wid || client.topwindow || 0;
    if (!wid) return;
    var hasNonAscii = /[^\x20-\x7e\r\n\t]/.test(text);
    if (hasNonAscii) {
      pasteText(client, text);
      return;
    }
    for (var i = 0; i < text.length; i++) {
      var ch = text[i];
      if (ch === "\n" || ch === "\r") {
        sendKeyPair(client, wid, "Return", 0xff0d, "\r", []);
      } else if (ch === "\t") {
        sendKeyPair(client, wid, "Tab", 0xff09, "\t", []);
      } else {
        var code = ch.charCodeAt(0);
        var keyname = ch;
        if (window.CHAR_TO_NAME && ch in window.CHAR_TO_NAME) {
          keyname = window.CHAR_TO_NAME[ch];
        }
        var mods = ch >= "A" && ch <= "Z" ? ["shift"] : [];
        sendKeyPair(client, wid, keyname, code, ch, mods);
      }
    }
  }

  function clampOffscreenWindows(client) {
    if (!client || !client.id_to_window || !client.desktop_width || !client.desktop_height) return;
    var dw = client.desktop_width;
    var dh = client.desktop_height;
    var keys = Object.keys(client.id_to_window);
    for (var i = 0; i < keys.length; i++) {
      var w = client.id_to_window[keys[i]];
      if (!w || w.override_redirect || w.minimized || w.maximized) continue;
      if (typeof w.x !== "number" || typeof w.y !== "number") continue;
      var maxX = Math.max(0, dw - Math.min(w.w || 200, dw) - 12);
      var maxY = Math.max(0, dh - Math.min(w.h || 120, dh) - 40);
      var nx = Math.min(Math.max(w.x, 0), maxX);
      var ny = Math.min(Math.max(w.y, 0), maxY);
      if (nx !== w.x || ny !== w.y) {
        try {
          if (typeof w.move === "function") w.move(nx, ny);
          else if (typeof w.move_resize === "function") w.move_resize(nx, ny, w.w, w.h);
        } catch (e) {
          // ignore race during window teardown
        }
      }
    }
  }

  // Xpra 7 can reuse a low X id. Keep open tabs in place and append each new one.
  var tabOrder = new Set();
  function snapshotWindows(client) {
    if (!client || !client.id_to_window) return [];
    var out = [];
    Object.keys(client.id_to_window).forEach(function (id) { tabOrder.add(id); });
    tabOrder.forEach(function (id) {
      var w = client.id_to_window[id];
      if (!w || w.override_redirect) {
        tabOrder.delete(id);
        return;
      }
      var meta = w.metadata || {};
      var cls = Array.isArray(meta["class-instance"]) ? meta["class-instance"][0] : String(meta["class-instance"] || "");
      out.push({
        wid: Number(w.wid),
        title: String(meta.title || cls || ("Window " + w.wid)),
        pid: meta.pid ? Number(meta.pid) : null,
        className: String(cls || ""),
        focused: Number(client.focused_wid) === Number(w.wid) || Number(client.topwindow) === Number(w.wid)
      });
    });
    return out;
  }

  function focusWindow(client, wid, pid) {
    if (!client || !client.id_to_window) return;
    var target = null;
    if (wid != null && client.id_to_window[wid]) {
      target = client.id_to_window[wid];
    } else if (pid != null) {
      var keys = Object.keys(client.id_to_window);
      for (var i = 0; i < keys.length; i++) {
        var w = client.id_to_window[keys[i]];
        if (w && !w.override_redirect && w.metadata && Number(w.metadata.pid) === Number(pid)) {
          target = w;
          break;
        }
      }
    }
    if (!target) return;
    try {
      if (target.minimized && typeof target.toggle_minimized === "function") {
        target.toggle_minimized();
      }
      if (typeof client.set_focus === "function") {
        client.set_focus(target);
      } else if (typeof target.focus === "function") {
        target.focus();
      }
      window.focus();
    } catch (e) {
      // ignore focus race
    }
  }

  // The keyboard is read from a field of labdeck's own, so that an input method works: a syllable
  // goes to the program when it is done. The other keys go from there to xpra's own handler, which
  // is on the document. With a finger the field is asked for (the keyboard button), as the
  // keyboard on the screen comes up with it.
  var fine = window.matchMedia("(pointer: fine)");
  var HANGUL = /[\u1100-\u11ff\u3130-\u318f\uac00-\ud7a3]/;
  /** Two Enter keys this close together are one press told twice (Chrome on macOS). */
  var SAME_ENTER_MS = 50;

  function takeKeyboard() {
    var ime = document.getElementById("labdeck-ime");
    if (ime && fine.matches && document.hasFocus() && document.activeElement !== ime) ime.focus({ preventScroll: true });
  }

  function setupIme() {
    // xpra's field takes the keyboard whenever a connection is made and whenever it loses it, also
    // from the terminal beside this page.
    var pasteboard = document.getElementById("pasteboard");
    if (pasteboard) pasteboard.focus = function () {};

    var ime = document.createElement("textarea");
    ime.id = "labdeck-ime";
    ime.rows = 1;
    ime.setAttribute("aria-label", "Keyboard input");
    ime.setAttribute("autocomplete", "off");
    ime.setAttribute("autocorrect", "off");
    ime.setAttribute("autocapitalize", "off");
    ime.setAttribute("spellcheck", "false");
    document.body.appendChild(ime);

    var composing = false;
    var ended = 0;
    // Enter pressed on an unfinished syllable: it follows the syllable.
    var enterWaits = false;
    var enterSent = -Infinity;

    function say(text) {
      sendTextToClient(getClient(), text);
    }
    function flush() {
      var text = ime.value;
      ime.value = "";
      if (text) say(text);
    }

    ime.addEventListener("compositionstart", function () {
      clearTimeout(ended);
      composing = true;
      ime.classList.add("composing");
    });
    ime.addEventListener("compositionend", function () {
      composing = false;
      ime.classList.remove("composing");
      clearTimeout(ended);
      // Safari writes the finished text into the field after it says that composing ended.
      ended = setTimeout(function () {
        if (composing) return;
        flush();
        if (enterWaits) {
          enterWaits = false;
          enterSent = performance.now();
          say("\n");
        }
      }, 0);
    });
    ime.addEventListener("input", function (e) {
      if (composing || e.isComposing) return;
      // The iPad's Korean keyboard rewrites the last syllable in place and does not say that it
      // composes: that one waits until the next key shows that it is done.
      var text = ime.value;
      var last = HANGUL.test(text.slice(-1)) ? text.slice(-1) : "";
      ime.value = last;
      if (text !== last) say(text.slice(0, text.length - last.length));
    });
    ime.addEventListener("keydown", function (e) {
      if (e.isComposing || e.keyCode === 229) {
        if (e.isComposing && e.key === "Enter") enterWaits = true;
        e.stopPropagation();
        return;
      }
      if (e.key === "Enter" && performance.now() - enterSent < SAME_ENTER_MS) {
        enterSent = -Infinity;
        e.preventDefault();
        e.stopPropagation();
        return;
      }
      // Hangul, and what is still in the field, are the field's.
      if ((e.key.length === 1 && HANGUL.test(e.key) && !e.ctrlKey && !e.metaKey) || (e.key === "Backspace" && ime.value)) {
        e.stopPropagation();
        return;
      }
      if (!/^(Shift|Control|Alt|Meta|CapsLock)/.test(e.key)) flush();
    });
    ime.addEventListener("blur", function () {
      if (!composing) flush();
    });
    // The text goes to the program's clipboard and Ctrl+V after it, not into the field.
    ime.addEventListener("paste", function (e) {
      e.preventDefault();
    });
    ["copy", "cut"].forEach(function (name) {
      ime.addEventListener(name, function (e) {
        var client = getClient();
        if (!client || !client.clipboard_buffer || !e.clipboardData) return;
        e.clipboardData.setData("text/plain", client.clipboard_buffer);
        e.preventDefault();
      });
    });

    window.addEventListener("focus", takeKeyboard);
    window.addEventListener("pointerdown", function (e) {
      window.focus();
      ime.style.left = Math.max(0, Math.min(e.clientX, window.innerWidth - 200)) + "px";
      ime.style.top = Math.max(0, Math.min(e.clientY, window.innerHeight - 30)) + "px";
    }, true);
    // After the browser and xpra have done with the click, which take the keyboard from the field.
    ["pointerup", "click"].forEach(function (name) {
      window.addEventListener(name, function () {
        setTimeout(takeKeyboard, 0);
      }, true);
    });
    takeKeyboard();
  }

  // iPad touch gestures: tap -> click, drag -> drag, two-finger scroll -> wheel, long press -> right-click.
  function setupTouch() {
    var longPressTimer = 0;
    var longPressFired = false;
    var singleStart = null;
    var dragging = false;
    var twoFingerLast = null;

    function clearLongPress() {
      if (longPressTimer) {
        clearTimeout(longPressTimer);
        longPressTimer = 0;
      }
    }

    function targetCanvas(touch) {
      var el = document.elementFromPoint(touch.clientX, touch.clientY);
      if (el && el.tagName === "CANVAS") return el;
      return el && el.closest ? el.closest("div.window")?.querySelector("canvas") : null;
    }

    function dispatchMouse(el, type, clientX, clientY, button) {
      if (!el) return;
      var evt = new MouseEvent(type, {
        bubbles: true,
        cancelable: true,
        view: window,
        clientX: clientX,
        clientY: clientY,
        button: button,
        buttons: type === "mouseup" ? 0 : (button === 2 ? 2 : 1)
      });
      el.dispatchEvent(evt);
    }

    document.addEventListener("touchstart", function (e) {
      var canvas = e.touches.length > 0 ? targetCanvas(e.touches[0]) : null;
      if (!canvas) return;
      if (e.touches.length === 2) {
        clearLongPress();
        singleStart = null;
        dragging = false;
        twoFingerLast = {
          x: (e.touches[0].clientX + e.touches[1].clientX) / 2,
          y: (e.touches[0].clientY + e.touches[1].clientY) / 2,
          canvas: canvas
        };
        e.preventDefault();
        return;
      }
      if (e.touches.length === 1) {
        var t = e.touches[0];
        twoFingerLast = null;
        longPressFired = false;
        dragging = false;
        singleStart = { x: t.clientX, y: t.clientY, canvas: canvas };
        clearLongPress();
        longPressTimer = setTimeout(function () {
          if (!singleStart || dragging) return;
          longPressFired = true;
          dispatchMouse(singleStart.canvas, "mousemove", singleStart.x, singleStart.y, 0);
          dispatchMouse(singleStart.canvas, "mousedown", singleStart.x, singleStart.y, 2);
          dispatchMouse(singleStart.canvas, "mouseup", singleStart.x, singleStart.y, 2);
        }, 500);
      }
    }, { passive: false, capture: true });

    document.addEventListener("touchmove", function (e) {
      if (e.touches.length === 2 && twoFingerLast) {
        var mx = (e.touches[0].clientX + e.touches[1].clientX) / 2;
        var my = (e.touches[0].clientY + e.touches[1].clientY) / 2;
        var dx = twoFingerLast.x - mx;
        var dy = twoFingerLast.y - my;
        twoFingerLast.x = mx;
        twoFingerLast.y = my;
        if (Math.abs(dx) > 0.5 || Math.abs(dy) > 0.5) {
          var wheel = new WheelEvent("wheel", {
            bubbles: true,
            cancelable: true,
            clientX: mx,
            clientY: my,
            deltaX: dx * 2,
            deltaY: dy * 2,
            deltaMode: 0
          });
          twoFingerLast.canvas.dispatchEvent(wheel);
        }
        e.preventDefault();
        return;
      }
      if (e.touches.length === 1 && singleStart && !longPressFired) {
        var t = e.touches[0];
        var dist = Math.hypot(t.clientX - singleStart.x, t.clientY - singleStart.y);
        if (!dragging && dist > 8) {
          clearLongPress();
          dragging = true;
          dispatchMouse(singleStart.canvas, "mousemove", singleStart.x, singleStart.y, 0);
          dispatchMouse(singleStart.canvas, "mousedown", singleStart.x, singleStart.y, 0);
        }
        if (dragging) {
          dispatchMouse(singleStart.canvas, "mousemove", t.clientX, t.clientY, 0);
          e.preventDefault();
        }
      }
    }, { passive: false, capture: true });

    document.addEventListener("touchend", function (e) {
      clearLongPress();
      if (e.touches.length < 2) twoFingerLast = null;
      if (singleStart) {
        var endTouch = e.changedTouches && e.changedTouches[0];
        var ex = endTouch ? endTouch.clientX : singleStart.x;
        var ey = endTouch ? endTouch.clientY : singleStart.y;
        if (dragging) {
          dispatchMouse(singleStart.canvas, "mouseup", ex, ey, 0);
        } else if (!longPressFired) {
          dispatchMouse(singleStart.canvas, "mousemove", ex, ey, 0);
          dispatchMouse(singleStart.canvas, "mousedown", ex, ey, 0);
          dispatchMouse(singleStart.canvas, "mouseup", ex, ey, 0);
        }
        singleStart = null;
        dragging = false;
      }
    }, { passive: false, capture: true });

    document.addEventListener("touchcancel", function () {
      clearLongPress();
      singleStart = null;
      dragging = false;
      twoFingerLast = null;
    }, { passive: true, capture: true });
  }

  window.addEventListener("message", function (event) {
    if (event.source !== window.parent || !event.data || typeof event.data.type !== "string") return;
    if (parentOrigin === "*" && event.origin && event.origin !== "null") parentOrigin = event.origin;
    var client = getClient();
    switch (event.data.type) {
      case "labdeck-xpra-theme":
        if (typeof event.data.bg === "string") {
          document.documentElement.style.setProperty("--labdeck-xpra-bg", event.data.bg);
        }
        break;
      case "labdeck-xpra-layout":
        if (client && typeof event.data.layout === "string") {
          client.keyboard_layout = event.data.layout;
          if (typeof client._check_browser_language === "function") {
            client._check_browser_language(event.data.layout);
          }
        }
        break;
      case "labdeck-xpra-swap":
        if (client) {
          client.swap_keys = Boolean(event.data.swap);
        }
        break;
      case "labdeck-xpra-focus":
        focusWindow(client, event.data.wid, event.data.pid);
        break;
      case "labdeck-xpra-paste":
        if (typeof event.data.text === "string") {
          if (event.data.paste) pasteText(client, event.data.text);
          else pushClipboardToX11(client, event.data.text);
        }
        break;
      case "labdeck-xpra-keyboard": {
        var ime = document.getElementById("labdeck-ime");
        if (ime) {
          ime.focus();
          ime.click();
        }
        break;
      }
    }
  });

  // Fix xpra-html5's upstream bug where jQuery(win.div).position() returns CSS-scaled coords
  // while getMouse() multiplies by client.scale, causing click drift when scale > 1.
  function patchScaledPosition() {
    if (!window.jQuery || window.jQuery.fn.__labdeckPatched) return;
    var origPos = window.jQuery.fn.position;
    window.jQuery.fn.position = function () {
      var res = origPos.apply(this, arguments);
      var client = getClient();
      if (res && client && client.scale && client.scale !== 1 && this.hasClass && this.hasClass("window")) {
        return { left: res.left * client.scale, top: res.top * client.scale };
      }
      return res;
    };
    window.jQuery.fn.__labdeckPatched = true;
  }

  document.addEventListener("DOMContentLoaded", function () {
    setDpiFromScale();
    patchScaledPosition();
    patchClient();
    setupIme();
    setupTouch();
  });

  // Poll xpra client connection, window list, first paint, and clipboard updates.
  var lastConnected = false;
  setInterval(function () {
    var client = getClient();
    if (!client) return;
    var connected = Boolean(client.connected);
    if (connected !== lastConnected) {
      lastConnected = connected;
      post({ type: "labdeck-xpra-state", attempt: attempt, connected: connected });
    }
    var wins = snapshotWindows(client);
    clampOffscreenWindows(client);
    var json = JSON.stringify(wins);
    if (json !== lastWindowsJson) {
      lastWindowsJson = json;
      post({ type: "labdeck-xpra-windows", windows: wins });
    }
    if (!firstPaintSent && document.querySelector("div.window canvas")) {
      firstPaintSent = true;
      post({
        type: "labdeck-xpra-state",
        attempt: attempt,
        connected: connected,
        firstPaintMs: Math.round(performance.now() - startTs)
      });
    }
    if (typeof client.clipboard_buffer === "string" && client.clipboard_buffer && client.clipboard_buffer !== lastClipText) {
      lastClipText = client.clipboard_buffer;
      post({ type: "labdeck-xpra-clipboard", text: lastClipText });
    }
  }, 400);
})();
