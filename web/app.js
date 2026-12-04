// HTML5/WebAssembly frontend controller for zzt-port (ADR 0071).

const PREFS_KEY = "zzt_port_web_prefs_v1";

const stageEl = document.getElementById("stage");
const canvasEl = document.getElementById("screen");
const ctx = canvasEl.getContext("2d", { alpha: false });
const bannerEl = document.getElementById("banner");
const statusEl = document.getElementById("status-line");

const btnOpen = document.getElementById("btn-open");
const btnDemo = document.getElementById("btn-demo");
const btnSave = document.getElementById("btn-save");
const btnJson = document.getElementById("btn-json");
const btnSound = document.getElementById("btn-sound");
const btnFullscreen = document.getElementById("btn-fullscreen");
const fileInput = document.getElementById("file-input");

const selAspect = document.getElementById("sel-aspect");
const selScanlines = document.getElementById("sel-scanlines");
const selVideo = document.getElementById("sel-video");
const selSpeed = document.getElementById("sel-speed");

let wasm = null;
let player = null;
let imageData = null;

// WebAudio state (unlocked on first user gesture).
let audioCtx = null;
let workletNode = null;
let scriptNode = null;
let audioGen = 0;
let sentSamples = 0;
let reportedBuffered = 0;
let reportedReceivedSamples = 0;
let audioUnlocked = false;
let audioInitializing = false;
let audioWorkletReady = false;

function randomSeed() {
  if (globalThis.crypto && crypto.getRandomValues) {
    const buf = new Uint32Array(1);
    crypto.getRandomValues(buf);
    return buf[0] || 1;
  }
  return ((Date.now() ^ (Math.random() * 0xffffffff)) >>> 0) || 1;
}

function showBanner(html, isError = false) {
  bannerEl.innerHTML = html;
  bannerEl.className = isError ? "banner visible error" : "banner visible";
}

function clearBanner() {
  bannerEl.className = "banner";
  bannerEl.textContent = "";
}

function loadPrefs() {
  try {
    const raw = localStorage.getItem(PREFS_KEY);
    if (!raw) return {};
    return JSON.parse(raw) || {};
  } catch {
    return {};
  }
}

function savePrefs() {
  if (!player) return;
  try {
    localStorage.setItem(
      PREFS_KEY,
      JSON.stringify({
        aspect: player.aspect(),
        scanlines: player.scanlines(),
        video: player.video_mode(),
        sound: player.sound_enabled(),
      }),
    );
  } catch {
    // Ignore storage errors in private/sandboxed frames.
  }
}

function surfaceDimensionsForAspect(aspect) {
  // Exact 2x horizontal (1280px) gives crisp sharp-bilinear 4:3 CRT (1280x960)
  // and bit-exact 2x Native EGA (1280x700) with zero scanline moire.
  if (aspect === "native") {
    return { width: 1280, height: 700 };
  }
  return { width: 1280, height: 960 };
}

function ensureCanvasSize() {
  if (!player) return;
  const { width, height } = surfaceDimensionsForAspect(player.aspect());
  if (canvasEl.width !== width || canvasEl.height !== height) {
    canvasEl.width = width;
    canvasEl.height = height;
    imageData = null;
  }
  if (!imageData || imageData.width !== width || imageData.height !== height) {
    imageData = ctx.createImageData(width, height);
  }
}

function syncToolbarFromPlayer() {
  if (!player) return;
  selAspect.value = player.aspect();
  selScanlines.value = player.scanlines();
  selVideo.value = player.video_mode();
  selSpeed.value = String(player.speed());
  const soundOn = player.sound_enabled();
  btnSound.textContent = soundOn ? "Sound: On" : "Sound: Off";
}

let lastStatusKey = "";
let activeGamepadName = "";
function updateStatusLine() {
  if (!player) return;
  const world = player.world_name();
  const board = player.board_title();
  const idx = player.board_index();
  const mode = player.mode_name();
  const audioHint = !player.sound_enabled()
    ? "Muted"
    : audioUnlocked
      ? "WebAudio active"
      : "Click or press a key to enable sound";
  const padHint = activeGamepadName ? ` · Controller: ${activeGamepadName}` : "";
  const key = `${world}|${board}|${idx}|${mode}|${audioHint}|${padHint}`;
  if (key === lastStatusKey) return;
  lastStatusKey = key;
  statusEl.innerHTML =
    `World: <strong>${escapeHtml(world)}</strong> · ` +
    `Board ${idx}: <strong>${escapeHtml(board || "(untitled)")}</strong> · ` +
    `Mode: <strong>${escapeHtml(mode)}</strong> · ${escapeHtml(audioHint)}` +
    (activeGamepadName ? ` · Controller: <strong>${escapeHtml(activeGamepadName)}</strong>` : "");
}

function escapeHtml(text) {
  return String(text)
    .replaceAll("&", "&amp;")
    .replaceAll("<", "&lt;")
    .replaceAll(">", "&gt;")
    .replaceAll('"', "&quot;")
    .replaceAll("'", "&#39;");
}

// ---------------------------------------------------------------------------
// WebAudio PC-speaker bridge (AudioWorklet with ScriptProcessor fallback)
// ---------------------------------------------------------------------------

async function unlockAudio() {
  if (!player) return;
  if (audioCtx) {
    if (audioCtx.state === "suspended") {
      try {
        await audioCtx.resume();
      } catch {
        return;
      }
    }
    const wasUnlocked = audioUnlocked;
    audioUnlocked = audioCtx.state === "running";
    if (!wasUnlocked && audioUnlocked) {
      // Discard any stale pre-unlock title music so first click never bursts.
      player.clear_audio();
      flushWorkletAudio();
    }
    updateStatusLine();
    return;
  }
  if (audioInitializing) return;
  audioInitializing = true;

  try {
    const AudioContextCtor = window.AudioContext || window.webkitAudioContext;
    if (!AudioContextCtor) {
      return;
    }
    audioCtx = new AudioContextCtor();

    if (audioCtx.audioWorklet) {
      try {
        await audioCtx.audioWorklet.addModule("./audio-worklet.js");
        workletNode = new AudioWorkletNode(audioCtx, "zzt-pc-speaker", {
          numberOfInputs: 0,
          numberOfOutputs: 1,
          outputChannelCount: [2],
        });
        workletNode.port.onmessage = (event) => {
          const msg = event.data;
          if (!msg || msg.type !== "level" || msg.gen !== audioGen) return;
          reportedBuffered = msg.buffered;
          reportedReceivedSamples = msg.receivedSamples;
        };
        workletNode.connect(audioCtx.destination);
        audioWorkletReady = true;
      } catch {
        // Fallback when served over an insecure context where AudioWorklet is blocked.
        installScriptProcessorFallback();
      }
    } else {
      installScriptProcessorFallback();
    }

    if (audioCtx.state === "suspended") {
      await audioCtx.resume();
    }
    audioUnlocked = audioCtx.state === "running";
    if (audioUnlocked) {
      player.clear_audio();
      flushWorkletAudio();
    }
    updateStatusLine();
  } catch {
    // Audio stays gracefully disabled if browser refuses autoplay.
  } finally {
    audioInitializing = false;
  }
}

function installScriptProcessorFallback() {
  if (!audioCtx || typeof audioCtx.createScriptProcessor !== "function") {
    return;
  }
  const bufferSize = 1024;
  scriptNode = audioCtx.createScriptProcessor(bufferSize, 0, 1);
  scriptNode.onaudioprocess = (event) => {
    const out = event.outputBuffer.getChannelData(0);
    if (player && player.sound_enabled()) {
      player.fill_audio_samples(out, audioCtx.sampleRate);
    } else {
      out.fill(0);
    }
  };
  scriptNode.connect(audioCtx.destination);
}

function pumpWorkletAudio() {
  if (!player || !audioCtx || !audioWorkletReady || !workletNode || audioCtx.state !== "running") {
    return;
  }
  const sampleRate = Math.round(audioCtx.sampleRate);
  // Target ~60 ms of buffered PC-speaker audio so frame jitter never starves audio.
  const targetSamples = Math.round(sampleRate * 0.06);
  const maxChunk = Math.round(sampleRate * 0.04);
  const inFlight = Math.max(0, sentSamples - reportedReceivedSamples);
  const effectiveBuffered = reportedBuffered + inFlight;
  const deficit = targetSamples - effectiveBuffered;
  if (deficit <= 128) {
    return;
  }
  const count = Math.min(deficit, maxChunk);
  const chunk = new Float32Array(count);
  player.fill_audio_samples(chunk, sampleRate);
  sentSamples += count;
  workletNode.port.postMessage({ type: "pcm", samples: chunk, gen: audioGen }, [chunk.buffer]);
}

function flushWorkletAudio() {
  audioGen++;
  sentSamples = 0;
  reportedBuffered = 0;
  reportedReceivedSamples = 0;
  if (workletNode) {
    workletNode.port.postMessage({ type: "clear", gen: audioGen });
  }
}

// ---------------------------------------------------------------------------
// File loading, drag & drop, and .SAV / JSON downloads
// ---------------------------------------------------------------------------

async function loadFile(file) {
  if (!player || !file) return;
  try {
    clearBanner();
    const lower = file.name.toLowerCase();
    if (lower.endsWith(".json")) {
      const text = await file.text();
      player.load_world_json(text, file.name, randomSeed());
    } else {
      const bytes = new Uint8Array(await file.arrayBuffer());
      player.load_world_bytes(bytes, file.name, randomSeed());
    }
    flushWorkletAudio();
    syncToolbarFromPlayer();
    updateStatusLine();
    stageEl.focus();
  } catch (err) {
    showBanner(`Could not load <code>${escapeHtml(file.name)}</code>: ${escapeHtml(err)}`, true);
  }
}

function triggerDownload(blob, fileName) {
  const url = URL.createObjectURL(blob);
  const link = document.createElement("a");
  link.href = url;
  link.download = fileName;
  document.body.appendChild(link);
  link.click();
  link.remove();
  setTimeout(() => URL.revokeObjectURL(url), 1000);
}

function downloadSaveSnapshot() {
  if (!player) return;
  try {
    const bytes = player.save_game_bytes();
    const stem = (player.world_name() || "SAVED").replace(/[^A-Za-z0-9_-]/g, "_");
    triggerDownload(new Blob([bytes], { type: "application/octet-stream" }), `${stem}.sav`);
  } catch (err) {
    showBanner(`Could not export .SAV snapshot: ${escapeHtml(err)}`, true);
  }
}

function downloadWorldJson() {
  if (!player) return;
  try {
    const json = player.export_world_json();
    const stem = (player.world_name() || "WORLD").replace(/[^A-Za-z0-9_-]/g, "_");
    triggerDownload(new Blob([json], { type: "application/json;charset=utf-8" }), `${stem}.json`);
  } catch (err) {
    showBanner(`Could not export world JSON: ${escapeHtml(err)}`, true);
  }
}

function handleHostAction(action) {
  switch (action) {
    case "open_world":
      fileInput.accept = ".zzt,.ZZT,.json,.JSON";
      fileInput.click();
      break;
    case "open_restore":
      fileInput.accept = ".sav,.SAV,.zzt,.ZZT";
      fileInput.click();
      break;
    case "download_save":
      downloadSaveSnapshot();
      break;
    default:
      break;
  }
}

// ---------------------------------------------------------------------------
// Input & Fullscreen
// ---------------------------------------------------------------------------

function isInteractiveControl(target) {
  if (!target) return false;
  const tag = target.tagName;
  return tag === "SELECT" || tag === "INPUT" || tag === "TEXTAREA" || tag === "BUTTON";
}

function shouldPreventDefault(event) {
  if (event.altKey && event.code === "Enter") return true;
  if (
    event.code.startsWith("Arrow") ||
    event.code === "Space" ||
    event.code === "Enter" ||
    event.code === "NumpadEnter" ||
    event.code === "PageUp" ||
    event.code === "PageDown" ||
    event.code === "Home" ||
    event.code === "End" ||
    event.code === "Backspace"
  ) {
    return true;
  }
  return false;
}

function toggleFullscreen() {
  if (document.fullscreenElement) {
    document.exitFullscreen().catch(() => {});
  } else {
    stageEl.requestFullscreen().catch(() => {});
  }
}

window.addEventListener("keydown", (event) => {
  if (!player) return;
  if (event.ctrlKey || event.metaKey) return;

  if (event.altKey && event.code === "Enter") {
    event.preventDefault();
    toggleFullscreen();
    return;
  }
  // Never leak other browser/OS Alt shortcuts (Alt+Left, Alt+H, etc.) into ZZT.
  if (event.altKey) return;

  if (isInteractiveControl(event.target)) {
    return;
  }

  unlockAudio();

  // Open file pickers synchronously inside the user-gesture handler on the
  // title screen so Firefox/Safari allow `<input type="file">.click()`.
  if (player.mode_name() === "monitor" && !event.shiftKey && !event.repeat) {
    if (event.code === "KeyW") {
      event.preventDefault();
      fileInput.accept = ".zzt,.ZZT,.json,.JSON";
      fileInput.click();
      return;
    }
    if (event.code === "KeyR") {
      event.preventDefault();
      fileInput.accept = ".sav,.SAV,.zzt,.ZZT";
      fileInput.click();
      return;
    }
  }

  if (shouldPreventDefault(event)) {
    event.preventDefault();
  }

  player.key_down(event.code, event.key, event.shiftKey, event.repeat);
});

window.addEventListener("keyup", (event) => {
  if (!player) return;
  player.key_up(event.code, event.key, event.shiftKey);
});

window.addEventListener("blur", () => {
  gpReleaseHeldDir();
  gpState.menuDir = null;
  if (player) player.blur();
});

document.addEventListener("visibilitychange", () => {
  if (document.hidden) {
    gpReleaseHeldDir();
    gpState.menuDir = null;
    if (player) player.blur();
  }
});

// Toolbar wiring (return focus to stage so `Enter`/`Space` never re-trigger buttons)
btnOpen.addEventListener("click", () => {
  unlockAudio();
  btnOpen.blur();
  stageEl.focus();
  fileInput.accept = ".zzt,.ZZT,.sav,.SAV,.json,.JSON";
  fileInput.click();
});

fileInput.addEventListener("change", () => {
  const file = fileInput.files && fileInput.files[0];
  fileInput.value = "";
  if (file) loadFile(file);
  stageEl.focus();
});

btnDemo.addEventListener("click", () => {
  if (!player) return;
  unlockAudio();
  clearBanner();
  try {
    player.load_demo(randomSeed());
    flushWorkletAudio();
    syncToolbarFromPlayer();
    updateStatusLine();
  } catch (err) {
    showBanner(`Could not reload DEMO.ZZT: ${escapeHtml(err)}`, true);
  }
  btnDemo.blur();
  stageEl.focus();
});

btnSave.addEventListener("click", () => {
  unlockAudio();
  downloadSaveSnapshot();
  btnSave.blur();
  stageEl.focus();
});

btnJson.addEventListener("click", () => {
  unlockAudio();
  downloadWorldJson();
  btnJson.blur();
  stageEl.focus();
});

btnSound.addEventListener("click", () => {
  if (!player) return;
  unlockAudio();
  const enabled = player.toggle_sound();
  if (!enabled) flushWorkletAudio();
  syncToolbarFromPlayer();
  savePrefs();
  updateStatusLine();
  btnSound.blur();
  stageEl.focus();
});

btnFullscreen.addEventListener("click", () => {
  unlockAudio();
  toggleFullscreen();
  btnFullscreen.blur();
  stageEl.focus();
});

selAspect.addEventListener("change", () => {
  if (!player) return;
  player.set_aspect(selAspect.value);
  ensureCanvasSize();
  savePrefs();
  selAspect.blur();
  stageEl.focus();
});

selScanlines.addEventListener("change", () => {
  if (!player) return;
  player.set_scanlines(selScanlines.value);
  savePrefs();
  selScanlines.blur();
  stageEl.focus();
});

selVideo.addEventListener("change", () => {
  if (!player) return;
  player.set_video_mode(selVideo.value);
  savePrefs();
  selVideo.blur();
  stageEl.focus();
});

selSpeed.addEventListener("change", () => {
  if (!player) return;
  player.set_speed(Number(selSpeed.value));
  selSpeed.blur();
  stageEl.focus();
});

stageEl.addEventListener("pointerdown", () => {
  unlockAudio();
  stageEl.focus();
});

// Drag & drop support anywhere on the page (files only)
let dragDepth = 0;
function isFileDrag(event) {
  return Boolean(event.dataTransfer && Array.from(event.dataTransfer.types || []).includes("Files"));
}

window.addEventListener("dragenter", (event) => {
  if (!isFileDrag(event)) return;
  event.preventDefault();
  dragDepth++;
  stageEl.classList.add("dragging");
});

window.addEventListener("dragover", (event) => {
  if (!isFileDrag(event)) return;
  event.preventDefault();
});

window.addEventListener("dragleave", (event) => {
  if (!isFileDrag(event)) return;
  event.preventDefault();
  dragDepth = Math.max(0, dragDepth - 1);
  if (dragDepth === 0) {
    stageEl.classList.remove("dragging");
  }
});

window.addEventListener("drop", (event) => {
  if (!isFileDrag(event)) return;
  event.preventDefault();
  dragDepth = 0;
  stageEl.classList.remove("dragging");
  unlockAudio();
  const file = event.dataTransfer && event.dataTransfer.files && event.dataTransfer.files[0];
  if (file) loadFile(file);
});

// ---------------------------------------------------------------------------
// HTML5 Gamepad API bridge (ADR 0072: couch-playable bindings, XInput/DInput)
// ---------------------------------------------------------------------------

const GP_DEADZONE = 0.5;
const GP_MENU_INITIAL_DELAY_MS = 220;
const GP_TEXT_REPEAT_MS = 35;
const GP_SLIDER_REPEAT_MS = 45;

const gpState = {
  prevButtons: [],
  shiftAccepted: false,
  heldDirCode: null,
  heldDirShift: false,
  menuDir: null,
  menuStartedMs: 0,
  menuLastMs: 0,
  lastMode: "",
};

function gpButtonDown(pad, index) {
  const b = pad.buttons && pad.buttons[index];
  return Boolean(b && (b.pressed || b.value > 0.5));
}

function gpCardinal(x, y) {
  const ax = Math.abs(x || 0);
  const ay = Math.abs(y || 0);
  if (ax > ay) {
    if (x <= -GP_DEADZONE) return "ArrowLeft";
    if (x >= GP_DEADZONE) return "ArrowRight";
  } else {
    if (y <= -GP_DEADZONE) return "ArrowUp";
    if (y >= GP_DEADZONE) return "ArrowDown";
  }
  return null;
}

function gpMoveDirection(pad) {
  const up = gpButtonDown(pad, 12);
  const down = gpButtonDown(pad, 13);
  const left = gpButtonDown(pad, 14);
  const right = gpButtonDown(pad, 15);
  const dy = (down ? 1 : 0) - (up ? 1 : 0);
  const dx = (right ? 1 : 0) - (left ? 1 : 0);
  if (dy < 0) return "ArrowUp";
  if (dy > 0) return "ArrowDown";
  if (dx < 0) return "ArrowLeft";
  if (dx > 0) return "ArrowRight";
  if (!pad.axes || pad.axes.length < 2) return null;
  return gpCardinal(pad.axes[0], pad.axes[1]);
}

function gpAimDirection(pad) {
  if (!pad.axes || pad.axes.length < 4) return null;
  return gpCardinal(pad.axes[2], pad.axes[3]);
}

function gpSendTap(code, key, shift = false) {
  if (!player) return;
  unlockAudio();
  player.key_down(code, key, shift, false);
  // Preserve active twin-stick / fire+move shift state when releasing an
  // unrelated discrete button tap so shooting does not silently revert to walking.
  player.key_up(code, key, gpState.heldDirShift);
}

function gpReleaseHeldDir() {
  if (gpState.heldDirCode) {
    if (player) {
      player.key_up(gpState.heldDirCode, gpState.heldDirCode, false);
    }
    gpState.heldDirCode = null;
    gpState.heldDirShift = false;
  }
}

function gpPaceMenuDir(dir, repeatMs, nowMs) {
  if (!dir) {
    gpState.menuDir = null;
    gpState.menuStartedMs = 0;
    gpState.menuLastMs = 0;
    return null;
  }
  if (gpState.menuDir !== dir) {
    gpState.menuDir = dir;
    gpState.menuStartedMs = nowMs;
    gpState.menuLastMs = nowMs;
    return dir;
  }
  if (
    nowMs - gpState.menuStartedMs >= GP_MENU_INITIAL_DELAY_MS &&
    nowMs - gpState.menuLastMs >= repeatMs
  ) {
    gpState.menuLastMs = nowMs;
    return dir;
  }
  return null;
}

function pollBrowserGamepad(nowMs) {
  if (
    !player ||
    document.hidden ||
    !document.hasFocus() ||
    typeof navigator.getGamepads !== "function"
  ) {
    gpReleaseHeldDir();
    gpState.menuDir = null;
    gpState.prevButtons = [];
    gpState.shiftAccepted = false;
    return;
  }
  const pads = navigator.getGamepads();
  let pad = null;
  if (pads) {
    for (let i = 0; i < pads.length; i++) {
      if (pads[i] && pads[i].connected) {
        pad = pads[i];
        break;
      }
    }
  }
  if (!pad) {
    if (activeGamepadName !== "") {
      activeGamepadName = "";
      gpReleaseHeldDir();
      gpState.prevButtons = [];
      gpState.shiftAccepted = false;
    }
    return;
  }

  const label = (pad.id || "Game Controller").replace(/\s*\(.*?\)\s*/g, " ").trim() || "Game Controller";
  if (activeGamepadName !== label) {
    activeGamepadName = label;
  }

  const south = gpButtonDown(pad, 0);
  const east = gpButtonDown(pad, 1);
  const west = gpButtonDown(pad, 2);
  const north = gpButtonDown(pad, 3);
  const lb = gpButtonDown(pad, 4);
  const rb = gpButtonDown(pad, 5);
  const rt = gpButtonDown(pad, 7);
  const select = gpButtonDown(pad, 8);
  const start = gpButtonDown(pad, 9);
  const fireHeld = south || rt;

  const prev = gpState.prevButtons;
  const edge = (idx, down) => down && !prev[idx];
  const prevFire = Boolean(prev[0] || prev[7]);
  if (!fireHeld) gpState.shiftAccepted = false;

  const firePressed = fireHeld && !prevFire && !gpState.shiftAccepted;
  const eastPressed = edge(1, east);
  const westPressed = edge(2, west);
  const northPressed = edge(3, north);
  const lbPressed = edge(4, lb);
  const rbPressed = edge(5, rb);
  const selectPressed = edge(8, select);
  const startPressed = edge(9, start);

  const mode = player.mode_name();
  const textOpen = typeof player.text_window_open === "function" && player.text_window_open();
  const effectiveMode = textOpen ? "text_window" : mode;
  if (gpState.lastMode !== effectiveMode) {
    gpState.lastMode = effectiveMode;
    gpReleaseHeldDir();
    gpState.menuDir = null;
  }

  const moveDir = gpMoveDirection(pad);
  const aimDir = gpAimDirection(pad);

  if (effectiveMode === "text_window") {
    const vDir =
      moveDir === "ArrowUp" || moveDir === "ArrowDown"
        ? moveDir
        : aimDir === "ArrowUp" || aimDir === "ArrowDown"
          ? aimDir
          : null;
    const paced = gpPaceMenuDir(vDir, GP_TEXT_REPEAT_MS, nowMs);
    if (paced) gpSendTap(paced, paced);
    if (firePressed) {
      gpState.shiftAccepted = true;
      gpSendTap("Enter", "Enter");
    } else if (startPressed) {
      gpSendTap("Enter", "Enter");
    }
    if (eastPressed) gpSendTap("Escape", "Escape");
    if (lbPressed) gpSendTap("PageUp", "PageUp");
    if (rbPressed) gpSendTap("PageDown", "PageDown");
  } else if (effectiveMode === "end_prompt") {
    if (firePressed) {
      gpState.shiftAccepted = true;
      gpSendTap("KeyY", "y");
    } else if (startPressed) {
      gpSendTap("KeyY", "y");
    }
    if (eastPressed) gpSendTap("KeyN", "n");
  } else if (effectiveMode === "speed") {
    const hDir = moveDir === "ArrowLeft" || moveDir === "ArrowRight" ? moveDir : null;
    const paced = gpPaceMenuDir(hDir, GP_SLIDER_REPEAT_MS, nowMs);
    if (paced) gpSendTap(paced, paced);
    if (firePressed) {
      gpState.shiftAccepted = true;
      gpSendTap("Enter", "Enter");
    } else if (startPressed) {
      gpSendTap("Enter", "Enter");
    }
    if (eastPressed) gpSendTap("Escape", "Escape");
  } else if (effectiveMode === "debug") {
    if (firePressed) {
      gpState.shiftAccepted = true;
      gpSendTap("Enter", "Enter");
    } else if (startPressed) {
      gpSendTap("Enter", "Enter");
    }
    if (eastPressed) gpSendTap("Escape", "Escape");
  } else if (effectiveMode === "monitor") {
    if (firePressed) {
      gpState.shiftAccepted = true;
      gpSendTap("KeyP", "p");
    } else if (startPressed) {
      gpSendTap("KeyP", "p");
    }
    if (eastPressed) gpSendTap("Escape", "Escape");
    if (selectPressed) gpSendTap("KeyS", "s");
    if (lbPressed || rbPressed) gpSendTap("KeyA", "a");
  } else if (effectiveMode === "playing" || effectiveMode === "paused" || effectiveMode === "game_over") {
    const desiredDir = aimDir || moveDir;
    const desiredShift = Boolean(aimDir) || (Boolean(moveDir) && fireHeld && !gpState.shiftAccepted);
    if (desiredDir !== gpState.heldDirCode || desiredShift !== gpState.heldDirShift) {
      gpReleaseHeldDir();
      if (desiredDir) {
        unlockAudio();
        player.key_down(desiredDir, desiredDir, desiredShift, false);
        gpState.heldDirCode = desiredDir;
        gpState.heldDirShift = desiredShift;
      }
    }
    if (!desiredDir && firePressed && effectiveMode === "playing") {
      gpSendTap("Space", " ");
    }
    if (eastPressed) gpSendTap("Escape", "Escape");
    if (westPressed || rbPressed) gpSendTap("KeyT", "t");
    if (northPressed) gpSendTap("KeyH", "h");
    if (startPressed) gpSendTap("KeyP", "p");
    if (selectPressed) gpSendTap("KeyS", "s");
    if (lbPressed) gpSendTap("KeyB", "b");
  }

  gpState.prevButtons = [
    south,
    east,
    west,
    north,
    lb,
    rb,
    gpButtonDown(pad, 6),
    rt,
    select,
    start,
  ];
}

window.addEventListener("gamepadconnected", () => {
  updateStatusLine();
});

window.addEventListener("gamepaddisconnected", () => {
  gpReleaseHeldDir();
  activeGamepadName = "";
  updateStatusLine();
});

// ---------------------------------------------------------------------------
// Main animation loop
// ---------------------------------------------------------------------------

function frame(timestampMs) {
  if (player) {
    pollBrowserGamepad(timestampMs);
    player.step_frame(timestampMs);

    const action = player.take_action();
    if (action) {
      handleHostAction(action);
    }

    ensureCanvasSize();
    const w = canvasEl.width;
    const h = canvasEl.height;
    const ptr = player.render_rgba_ptr(w, h);
    const len = player.render_rgba_len();
    if (len === imageData.data.length) {
      const view = new Uint8ClampedArray(wasm.memory.buffer, ptr, len);
      imageData.data.set(view);
      ctx.putImageData(imageData, 0, 0);
    }

    pumpWorkletAudio();

    // Keep speed & sound controls synced if changed via in-game keys (`S`, `B`).
    if (selSpeed.value !== String(player.speed())) {
      selSpeed.value = String(player.speed());
    }
    const wantSoundLabel = player.sound_enabled() ? "Sound: On" : "Sound: Off";
    if (btnSound.textContent !== wantSoundLabel) {
      btnSound.textContent = wantSoundLabel;
      if (!player.sound_enabled()) flushWorkletAudio();
      savePrefs();
    }

    updateStatusLine();
  }

  requestAnimationFrame(frame);
}

async function boot() {
  let mod;
  try {
    mod = await import("./pkg/zzt_port_wasm.js");
  } catch {
    showBanner(
      "WebAssembly bundle not built yet. Run <code>sh scripts/build-wasm.sh</code> from the repository root, then serve <code>web/</code> over HTTP (for example <code>python3 -m http.server -d web 8080</code>).",
      true,
    );
    statusEl.textContent = "Waiting for web/pkg/zzt_port_wasm.js";
    return;
  }

  try {
    wasm = await mod.default();
    player = new mod.ZztWebPlayer(randomSeed());

    const prefs = loadPrefs();
    if (prefs.aspect) player.set_aspect(prefs.aspect);
    if (prefs.scanlines) player.set_scanlines(prefs.scanlines);
    if (prefs.video) player.set_video_mode(prefs.video);
    if (typeof prefs.sound === "boolean") player.set_sound_enabled(prefs.sound);

    ensureCanvasSize();
    syncToolbarFromPlayer();
    updateStatusLine();
    stageEl.focus();
    requestAnimationFrame(frame);
  } catch (err) {
    showBanner(`Failed to initialize ZZT WebAssembly engine: ${escapeHtml(err)}`, true);
    statusEl.textContent = "Initialization failed";
  }
}

boot();
