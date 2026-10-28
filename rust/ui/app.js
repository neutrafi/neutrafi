window.addEventListener("error", (event) => {
    const node = document.getElementById("toast");
    if (node) { node.textContent = "JS error: " + (event.message || event.error); node.className = "toast error"; }
  });
  window.addEventListener("unhandledrejection", (event) => {
    const node = document.getElementById("toast");
    if (node) { node.textContent = "Promise error: " + (event.reason && event.reason.message ? event.reason.message : event.reason); node.className = "toast error"; }
  });
  const GRAPHIC_HZ = [31, 62, 125, 250, 500, 1000, 2000, 4000, 8000, 16000];
  const FILTER_TYPES = [
    ["peaking", "PK"], ["lowShelf", "LS"], ["highShelf", "HS"],
    ["lowPass", "LP"], ["highPass", "HP"], ["notch", "NO"],
    ["bandPass", "BP"], ["allPass", "AP"]
  ];
  const CHANNELS = [["both", "B"], ["left", "L"], ["right", "R"]];

  const isTauri = !!(window.__TAURI__ && window.__TAURI__.core && window.__TAURI__.core.invoke);
  const invoke = async (cmd, args = {}) => {
    if (isTauri) return window.__TAURI__.core.invoke(cmd, args);
    return mockInvoke(cmd, args);
  };

  let state = defaultState();
  let syncTimer = null;
  let busy = false;
  let audio = { running: false, sampleRate: 0, bufferFrames: 0, message: "Preview only" };

  function defaultState() {
    const settings = {
      enabled: true,
      preampDb: 0,
      graphic: { enabled: true, bandsDb: new Array(10).fill(0) },
      parametric: { enabled: true, bands: [] }
    };
    return { settings, suggestedPreampDb: 0, sampleRate: 48000, response: [], stageCount: 0, bandCount: 0, graphicBandCount: 10 };
  }

  function approxResponse(hz) {
    const s = state.settings;
    if (!s.enabled) return 0;
    let db = Number(s.preampDb) || 0;
    const bands = s.graphic && Array.isArray(s.graphic.bandsDb) ? s.graphic.bandsDb : [];
    for (let i = 0; i < bands.length; i++) {
      const gain = Number(bands[i]) || 0;
      if (!gain) continue;
      const oct = Math.log2(hz / GRAPHIC_HZ[i]);
      db += gain * Math.exp(-(oct * oct) / 0.42);
    }
    return db;
  }

  function responseFor(freqs) {
    if (state.response && state.response.length === freqs.length) {
      return state.response.map(p => Number(p.db) || 0);
    }
    return freqs.map(approxResponse);
  }

  function mockInvoke(cmd, args) {
    if (cmd === "get_state") {
      state.response = responsePoints();
      return Promise.resolve({ ...state, response: state.response });
    }
    if (cmd === "set_settings") {
      state.settings = normalizeSettings(args.settings);
      state.response = responsePoints();
      state.suggestedPreampDb = suggestedPreamp(state.settings);
      return Promise.resolve({ ...state, response: state.response });
    }
    if (cmd === "reset") {
      state = defaultState();
      state.response = responsePoints();
      return Promise.resolve({ ...state, response: state.response });
    }
    if (cmd === "export_apo") {
      return Promise.resolve(exportApoFallback(state.settings));
    }
    if (cmd === "audio_status" || cmd === "start_audio" || cmd === "stop_audio" || cmd === "restart_audio") {
      return Promise.resolve({ running: false, sampleRate: 0, bufferFrames: 0, message: "Open the desktop app to route system audio." });
    }
    if (cmd === "apply_apo") {
      return Promise.reject(new Error("APO import requires the desktop app (Tauri runtime)."));
    }
    return Promise.reject(new Error("Unavailable outside the desktop app."));
  }

  function responsePoints() {
    const freqs = [];
    for (let i = 0; i < 192; i++) freqs.push(20 * Math.pow(1000, i / 191));
    return freqs.map(hz => ({ hz, db: approxResponse(hz) }));
  }

  function suggestedPreamp(s) {
    let max = 0;
    if (s.graphic.enabled) for (const v of s.graphic.bandsDb || []) max = Math.max(max, Number(v) || 0);
    if (s.parametric.enabled) for (const b of s.parametric.bands || []) {
      if (b.enabled && ["peaking", "lowShelf", "highShelf"].includes(b.kind)) max = Math.max(max, Number(b.gainDb) || 0);
    }
    return Math.max(-24, Math.min(0, -max));
  }

  function normalizeSettings(raw) {
    const s = raw || {};
    const bands = Array.isArray(s.graphic && s.graphic.bandsDb) ? s.graphic.bandsDb.slice(0, 10) : [];
    while (bands.length < 10) bands.push(0);
    return {
      enabled: s.enabled !== false,
      preampDb: clamp(Number(s.preampDb) || 0, -24, 24),
      graphic: { enabled: !(s.graphic && s.graphic.enabled === false), bandsDb: bands.map(v => clamp(Number(v) || 0, -12, 12)) },
      parametric: {
        enabled: !(s.parametric && s.parametric.enabled === false),
        bands: (s.parametric && Array.isArray(s.parametric.bands) ? s.parametric.bands : []).slice(0, 16).map(b => ({
          enabled: b.enabled !== false,
          kind: b.kind || "peaking",
          frequencyHz: clamp(Number(b.frequencyHz) || 1000, 1, 24000),
          gainDb: clamp(Number(b.gainDb) || 0, -24, 24),
          q: clamp(Number(b.q) || 1, 0.1, 18),
          channel: b.channel || "both"
        }))
      }
    };
  }

  function clamp(v, lo, hi) { return Math.min(hi, Math.max(lo, v)); }
  function fmt(v, digits = 1) { return (Math.round(v * 10 ** digits) / 10 ** digits).toFixed(digits); }
  function el(id) { return document.getElementById(id); }

  function setStatus(text, kind = "") {
    const node = el("toast");
    node.textContent = text;
    node.className = "toast " + kind;
  }

  async function refresh() {
    try {
      const next = await invoke("get_state");
      state = normalizeState(next);
      renderAll();
      setStatus(isTauri ? "EQ engine ready" : "Preview mode — open the desktop app for APO import", isTauri ? "good" : "");
      await refreshAudio();
    } catch (error) {
      setStatus(String(error), "error");
    }
  }

  function normalizeState(next) {
    return {
      settings: normalizeSettings(next.settings),
      suggestedPreampDb: Number(next.suggestedPreampDb) || 0,
      sampleRate: Number(next.sampleRate) || 48000,
      response: Array.isArray(next.response) ? next.response : [],
      stageCount: Number(next.stageCount) || 0,
      bandCount: Number(next.bandCount) || 0,
      graphicBandCount: Number(next.graphicBandCount) || 10
    };
  }

  function renderAll() {
    el("bypass").checked = !!state.settings.enabled;
    el("preamp").value = state.settings.preampDb;
    el("preamp-num").value = fmt(state.settings.preampDb);
    el("suggested").textContent = state.suggestedPreampDb < -0.05 ? `Suggested: ${fmt(state.suggestedPreampDb)} dB` : "No headroom correction needed.";
    el("headroom").textContent = `${state.stageCount} stages · ${state.sampleRate / 1000} kHz`;
    renderAudioStatus();
    renderBands();
    renderParams();
    drawCurve();
    el("band-count").textContent = state.settings.parametric.bands.length;
  }

  function renderBands() {
    const container = el("bands");
    container.innerHTML = "";
    state.settings.graphic.bandsDb.forEach((value, index) => {
      const band = document.createElement("div");
      band.className = "band";
      band.innerHTML = `
        <div class="val" id="band-val-${index}">${fmt(value)}</div>
        <div class="slider-wrap"><input class="vertical" type="range" min="-12" max="12" step="0.1" value="${value}" aria-label="${GRAPHIC_HZ[index]} Hz gain"></div>
        <div class="hz">${GRAPHIC_HZ[index] >= 1000 ? (GRAPHIC_HZ[index] / 1000) + "k" : GRAPHIC_HZ[index]}</div>
      `;
      const input = band.querySelector("input");
      input.addEventListener("input", () => {
        const v = clamp(Number(input.value), -12, 12);
        state.settings.graphic.bandsDb[index] = v;
        el(`band-val-${index}`).textContent = fmt(v);
        localPreview();
        scheduleSync();
      });
      container.appendChild(band);
    });
  }

  function renderParams() {
    const list = el("params");
    const bands = state.settings.parametric.bands;
    if (!bands.length) {
      list.innerHTML = `<div class="empty">No parametric bands. Add one, or import an Equalizer APO config.</div>`;
      return;
    }
    list.innerHTML = "";
    bands.forEach((band, index) => {
      const row = document.createElement("div");
      row.className = "param-row" + (band.enabled ? "" : " off");
      row.innerHTML = `
        <input type="checkbox" ${band.enabled ? "checked" : ""} aria-label="Enable band ${index + 1}">
        <select aria-label="Filter type">${FILTER_TYPES.map(([value, label]) => `<option value="${value}" ${band.kind === value ? "selected" : ""}>${label}</option>`).join("")}</select>
        <input type="number" min="1" max="24000" step="1" value="${Math.round(band.frequencyHz)}" aria-label="Frequency">
        <input type="number" min="-24" max="24" step="0.1" value="${fmt(band.gainDb, 1)}" aria-label="Gain">
        <input type="number" min="0.1" max="18" step="0.01" value="${fmt(band.q, 2)}" aria-label="Q">
        <select aria-label="Channel">${CHANNELS.map(([value, label]) => `<option value="${value}" ${band.channel === value ? "selected" : ""}>${label}</option>`).join("")}</select>
        <button class="x" aria-label="Remove band ${index + 1}">×</button>
      `;
      const [check, type, freq, gain, q, channel, remove] = row.querySelectorAll("input, select, button");
      check.addEventListener("change", () => {
        band.enabled = check.checked; row.classList.toggle("off", !band.enabled); localPreview(); scheduleSync();
      });
      type.addEventListener("change", () => { band.kind = type.value; updateParamGainState(row, band); localPreview(); scheduleSync(); });
      freq.addEventListener("change", () => { band.frequencyHz = clamp(Number(freq.value) || 1000, 1, 24000); localPreview(); scheduleSync(); });
      gain.addEventListener("change", () => { band.gainDb = clamp(Number(gain.value) || 0, -24, 24); localPreview(); scheduleSync(); });
      q.addEventListener("change", () => { band.q = clamp(Number(q.value) || 1, 0.1, 18); localPreview(); scheduleSync(); });
      channel.addEventListener("change", () => { band.channel = channel.value; localPreview(); scheduleSync(); });
      remove.addEventListener("click", () => { state.settings.parametric.bands.splice(index, 1); renderAll(); scheduleSync(); });
      updateParamGainState(row, band);
      list.appendChild(row);
    });
  }

  function updateParamGainState(row, band) {
    const gain = row.querySelector('input[type="number"][aria-label="Gain"]');
    if (!gain) return;
    const uses = ["peaking", "lowShelf", "highShelf"].includes(band.kind);
    gain.disabled = !uses;
    gain.style.opacity = uses ? "1" : ".35";
  }

  function localPreview() {
    state.response = [];
    drawCurve();
  }

  function scheduleSync() {
    clearTimeout(syncTimer);
    syncTimer = setTimeout(sync, 140);
  }

  async function sync() {
    if (busy) return;
    busy = true;
    try {
      const next = await invoke("set_settings", { settings: state.settings });
      state = normalizeState(next);
      el("suggested").textContent = state.suggestedPreampDb < -0.05 ? `Suggested: ${fmt(state.suggestedPreampDb)} dB` : "No headroom correction needed.";
      el("headroom").textContent = `${state.stageCount} stages · ${state.sampleRate / 1000} kHz`;
      drawCurve();
      setStatus(audio.running ? "Applied — click Apply live to hear it." : "Applied", "good");
    } catch (error) {
      setStatus(String(error), "error");
    } finally {
      busy = false;
    }
  }

  function renderAudioStatus() {
    el("mode").textContent = audio.running ? `Live · ${(audio.sampleRate / 1000).toFixed(1)} kHz` : (isTauri ? "Preview" : "Preview mode");
    el("state-dot").style.background = audio.running ? "var(--good)" : (isTauri ? "var(--warn)" : "var(--faint)");
    el("state-dot").style.boxShadow = audio.running ? "0 0 8px rgba(94,224,160,.65)" : "none";
    el("audio-toggle").textContent = audio.running ? "Stop system audio" : "Start system audio";
    el("audio-toggle").classList.toggle("primary", !audio.running);
    el("apply-live").hidden = !audio.running;
  }

  async function refreshAudio() {
    try {
      const status = await invoke("audio_status");
      audio = normalizeAudio(status);
      renderAudioStatus();
    } catch (error) {
      audio = { running: false, sampleRate: 0, bufferFrames: 0, message: String(error) };
      renderAudioStatus();
    }
  }

  function normalizeAudio(status) {
    return {
      running: !!(status && status.running),
      sampleRate: Number(status && status.sampleRate) || 0,
      bufferFrames: Number(status && status.bufferFrames) || 0,
      message: String((status && status.message) || "")
    };
  }

  async function toggleAudio() {
    const button = el("audio-toggle");
    button.disabled = true;
    setStatus(audio.running ? "Stopping system audio…" : "Starting system audio… grant System Audio Recording if prompted, and start playback if the engine is idle.", "");
    try {
      const status = await invoke(audio.running ? "stop_audio" : "start_audio");
      audio = normalizeAudio(status);
      renderAudioStatus();
      setStatus(audio.running ? "Live system audio active." : "System audio stopped.", audio.running ? "good" : "");
    } catch (error) {
      setStatus(String(error), "error");
      await refreshAudio();
    } finally {
      button.disabled = false;
    }
  }

  async function applyLive() {
    if (!audio.running) return;
    setStatus("Applying EQ to live audio…", "");
    try {
      const status = await invoke("restart_audio");
      audio = normalizeAudio(status);
      renderAudioStatus();
      setStatus("Live EQ updated.", "good");
    } catch (error) {
      setStatus(String(error), "error");
    }
  }

  function drawCurve() {
    const canvas = el("curve");
    const parent = canvas.parentElement;
    const dpr = window.devicePixelRatio || 1;
    const width = parent.clientWidth;
    const height = parent.clientHeight;
    canvas.width = Math.round(width * dpr);
    canvas.height = Math.round(height * dpr);
    canvas.style.width = width + "px";
    canvas.style.height = height + "px";
    const ctx = canvas.getContext("2d");
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    ctx.clearRect(0, 0, width, height);

    const pad = { left: 36, right: 14, top: 18, bottom: 24 };
    const w = width - pad.left - pad.right;
    const h = height - pad.top - pad.bottom;
    const fMin = 20, fMax = 20000, dbMin = -18, dbMax = 18;
    const x = f => pad.left + (Math.log10(f) - Math.log10(fMin)) / (Math.log10(fMax) - Math.log10(fMin)) * w;
    const y = db => pad.top + (dbMax - db) / (dbMax - dbMin) * h;

    ctx.fillStyle = "#0d1116";
    ctx.fillRect(0, 0, width, height);

    // horizontal grid
    ctx.font = "9px ui-monospace, Menlo, monospace";
    ctx.textAlign = "right";
    ctx.textBaseline = "middle";
    for (const db of [18, 12, 6, 0, -6, -12, -18]) {
      const yy = y(db);
      ctx.strokeStyle = db === 0 ? "#3a4654" : "#1e252d";
      ctx.lineWidth = 1;
      ctx.beginPath(); ctx.moveTo(pad.left, yy); ctx.lineTo(width - pad.right, yy); ctx.stroke();
      ctx.fillStyle = db === 0 ? "#9fb0c3" : "#5c6877";
      ctx.fillText((db > 0 ? "+" : "") + db, pad.left - 7, yy);
    }
    // frequency grid
    const ticks = [20, 50, 100, 200, 500, 1000, 2000, 5000, 10000, 20000];
    ctx.textAlign = "center";
    ctx.textBaseline = "top";
    for (const f of ticks) {
      const xx = x(f);
      ctx.strokeStyle = "#1a2027";
      ctx.beginPath(); ctx.moveTo(xx, pad.top); ctx.lineTo(xx, height - pad.bottom); ctx.stroke();
      ctx.fillStyle = "#5c6877";
      ctx.fillText(f >= 1000 ? (f / 1000) + "k" : String(f), xx, height - pad.bottom + 5);
    }

    const freqs = [];
    for (let i = 0; i < 240; i++) freqs.push(20 * Math.pow(1000, i / 239));
    const values = responseFor(freqs);
    const gradient = ctx.createLinearGradient(0, pad.top, 0, height - pad.bottom);
    gradient.addColorStop(0, "rgba(103,212,255,.24)");
    gradient.addColorStop(1, "rgba(103,212,255,0)");

    ctx.beginPath();
    ctx.moveTo(x(freqs[0]), y(clamp(values[0], dbMin, dbMax)));
    for (let i = 1; i < freqs.length; i++) ctx.lineTo(x(freqs[i]), y(clamp(values[i], dbMin, dbMax)));
    ctx.lineTo(x(freqs[freqs.length - 1]), height - pad.bottom);
    ctx.lineTo(x(freqs[0]), height - pad.bottom);
    ctx.closePath();
    ctx.fillStyle = gradient;
    ctx.fill();

    ctx.beginPath();
    for (let i = 0; i < freqs.length; i++) {
      const xx = x(freqs[i]), yy = y(clamp(values[i], dbMin, dbMax));
      if (i === 0) ctx.moveTo(xx, yy); else ctx.lineTo(xx, yy);
    }
    ctx.strokeStyle = "rgba(103,212,255,.95)";
    ctx.lineWidth = 1.8;
    ctx.shadowColor = "rgba(103,212,255,.45)";
    ctx.shadowBlur = 8;
    ctx.stroke();
    ctx.shadowBlur = 0;

    // band dots
    const bands = state.settings.graphic.bandsDb;
    if (state.settings.graphic.enabled) {
      for (let i = 0; i < Math.min(bands.length, GRAPHIC_HZ.length); i++) {
        const f = GRAPHIC_HZ[i];
        const db = approxResponse(f);
        ctx.beginPath();
        ctx.arc(x(f), y(clamp(db, dbMin, dbMax)), 2.2, 0, Math.PI * 2);
        ctx.fillStyle = "#0d1116"; ctx.fill();
        ctx.strokeStyle = "rgba(103,212,255,.8)"; ctx.lineWidth = 1.2; ctx.stroke();
      }
    }

    if (!state.settings.enabled) {
      ctx.fillStyle = "rgba(11,13,16,.55)";
      ctx.fillRect(0, 0, width, height);
      ctx.fillStyle = "#9fb0c3";
      ctx.font = "600 12px ui-sans-serif, system-ui";
      ctx.textAlign = "center"; ctx.textBaseline = "middle";
      ctx.fillText("EQ bypassed", width / 2, height / 2);
    }
  }

  function exportApoFallback(settings) {
    const lines = [];
    if (settings.preampDb) lines.push(`Preamp: ${fmt(settings.preampDb)} dB`);
    lines.push(`GraphicEQ: ${GRAPHIC_HZ.map((hz, i) => `${hz} ${fmt(settings.graphic.bandsDb[i] || 0)}`).join("; ")}`);
    for (const b of settings.parametric.bands) {
      lines.push(`Filter: ${b.enabled ? "ON" : "OFF"} ${FILTER_TYPES.find(t => t[0] === b.kind)?.[1] || "PK"} Fc ${fmt(b.frequencyHz, 0)} Hz Gain ${fmt(b.gainDb)} dB Q ${fmt(b.q, 2)}`);
    }
    return lines.join("\n") + "\n";
  }

  function wire() {
    el("bypass").addEventListener("change", () => {
      state.settings.enabled = el("bypass").checked;
      renderAll(); scheduleSync();
    });
    el("preamp").addEventListener("input", () => {
      state.settings.preampDb = clamp(Number(el("preamp").value), -24, 24);
      el("preamp-num").value = fmt(state.settings.preampDb);
      localPreview(); scheduleSync();
    });
    el("preamp-num").addEventListener("change", () => {
      state.settings.preampDb = clamp(Number(el("preamp-num").value) || 0, -24, 24);
      el("preamp").value = state.settings.preampDb;
      el("preamp-num").value = fmt(state.settings.preampDb);
      localPreview(); scheduleSync();
    });
    el("auto-headroom").addEventListener("click", () => {
      const suggested = state.suggestedPreampDb < -0.05 ? state.suggestedPreampDb : suggestedPreamp(state.settings);
      state.settings.preampDb = suggested;
      el("preamp").value = suggested;
      el("preamp-num").value = fmt(suggested);
      localPreview(); scheduleSync();
    });
    el("add-band").addEventListener("click", () => {
      if (state.settings.parametric.bands.length >= 16) { setStatus("Maximum 16 parametric bands.", "error"); return; }
      state.settings.parametric.bands.push({ enabled: true, kind: "peaking", frequencyHz: 1000, gainDb: 0, q: 1, channel: "both" });
      renderAll(); scheduleSync();
    });
    el("apply-apo").addEventListener("click", async () => {
      const text = el("apo").value.trim();
      if (!text) { setStatus("Paste an Equalizer APO config first.", "error"); return; }
      try {
        const next = await invoke("apply_apo", { text });
        state = normalizeState(next);
        renderAll();
        setStatus("APO config applied.", "good");
      } catch (error) {
        setStatus(String(error), "error");
      }
    });
    el("export-apo").addEventListener("click", async () => {
      try {
        const text = await invoke("export_apo");
        el("apo").value = text;
        setStatus("APO config exported to the editor.", "good");
      } catch (error) {
        setStatus(String(error), "error");
      }
    });
    el("audio-toggle").addEventListener("click", toggleAudio);
    el("apply-live").addEventListener("click", applyLive);
    el("reset").addEventListener("click", async () => {
      try {
        const next = await invoke("reset");
        state = normalizeState(next);
        renderAll();
        setStatus("Reset to flat.", "good");
      } catch (error) {
        setStatus(String(error), "error");
      }
    });
    window.addEventListener("resize", drawCurve);
  }

  setStatus("Booting…");
  wire();
  refresh();
