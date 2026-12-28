// The translate button in the address bar, its card, and the workers that translate.
// The texts of a page come here from the app, go to a worker on this computer and back.
const LANGUAGE_SIZES = {};
const TRANSLATOR_IDLE = 60000;

const translateBtn = document.getElementById("translate-btn");
const translateCard = document.getElementById("translate-card");
const translateEl = (name) => document.getElementById("translate-" + name);
const languageNames = new Intl.DisplayNames([LOCALE || document.documentElement.lang || "en"], { type: "language" });
const languageName = (code) => {
  const name = languageNames.of(code);
  return name[0].toUpperCase() + name.slice(1);
};

// ---- The card ----
// What happens for a tab: { tab, step: "ask" | "installing" | "failed", from, to, ... }
let translateStep = null;

const frontTab = () => appState && appState.tabs.find((t) => t.id === appState.activeTabId);
const stepHere = (tab) => translateStep && translateStep.tab === tab.id ? translateStep : null;

function syncTranslate() {
  const tab = frontTab();
  if (!tab) return;
  // A question is about the page that was there when it came.
  const step = stepHere(tab);
  if (step && step.step !== "installing" && (step.url !== tab.url || tab.translatedTo === step.to && tab.translatedFrom === step.from)) translateStep = null;
  const isKnown = tab.language in LANGUAGE_SIZES || tab.language === "en";
  const isOffered = isKnown && tab.language !== appState.translateTo;
  const isOpen = translateCard.classList.contains("open");
  translateBtn.hidden = !isOffered && !tab.translatedTo && !isOpen && !stepHere(tab);
  translateBtn.classList.toggle("bookmarked", !!tab.translatedTo);
  document.body.classList.toggle("offers-translation", !translateBtn.hidden);
  if (!isOpen) return;
  if (translateCard.dataset.tab !== String(tab.id)) closePop();
  else drawTranslate();
}

function fillLanguages(select, picked) {
  if (!select.options.length) {
    const codes = ["en", ...Object.keys(LANGUAGE_SIZES)].map((code) => [code, languageName(code)]);
    codes.sort((a, b) => a[1].localeCompare(b[1], LOCALE));
    for (const [code, name] of codes) select.append(new Option(name, code));
  }
  if (picked) select.value = picked;
}

function drawTranslate(isNew = false) {
  const tab = frontTab();
  const step = stepHere(tab);
  const isBusy = step?.step === "installing";
  const from = translateEl("from");
  const to = translateEl("to");
  if (isNew) {
    fillLanguages(from, step?.from || tab.translatedFrom || tab.language || "en");
    const wanted = step?.to || tab.translatedTo || appState.translateTo;
    fillLanguages(to, wanted === from.value ? (wanted === "en" ? "id" : "en") : wanted);
  }
  const isSame = from.value === to.value;
  const isShown = tab.translatedFrom === from.value && tab.translatedTo === to.value && !step;
  translateEl("title").textContent = isBusy ? tr("Downloading the language")
    : step?.step === "ask" ? tr("Download this language?")
      : step ? tr("The translation did not work") : isShown ? tr("This page is translated") : tr("Translate this page?");
  translateEl("text").textContent = isBusy ? tr("{0}% done. Zivar translates the page after this.", step.percent)
    : step?.step === "ask" ? tr("Zivar gets it once from Mozilla, about {0} MB. After that it translates on this computer, and no text of a page leaves it.", Math.ceil(step.bytes / 1e6))
      : step ? say(step.message).replace(/([^.])$/, "$1.") : tr("Zivar translates on this computer. No text of the page leaves it.");
  for (const select of [from, to]) select.disabled = isBusy;
  translateEl("progress").hidden = !isBusy;
  if (isBusy) translateEl("progress").value = step.percent;
  translateEl("original").hidden = !tab.translatedTo;
  const yes = translateEl("yes");
  yes.hidden = isBusy || isShown;
  yes.disabled = isSame;
  yes.textContent = step?.step === "ask" ? tr("Download") : step ? tr("Try again") : tr("Translate");
  placeTranslate();
}

function placeTranslate() {
  const r = translateBtn.getBoundingClientRect();
  placePop(translateCard, { left: r.right - translateCard.offsetWidth, top: r.bottom + 4 });
  syncOverlaySize();
}

window.openTranslate = () => {
  const tab = frontTab();
  if (openMenu === translateCard) return closePop();
  if (!/^https?:|^file:/.test(tab.url)) return window.onToast(tr("Go to a website first, then try this again"));
  translateBtn.hidden = false;
  document.body.classList.add("offers-translation");
  translateCard.dataset.tab = tab.id;
  openPop(translateCard, { anchor: translateBtn, alignRight: true });
  drawTranslate(true);
  translateEl(translateEl("yes").hidden ? "original" : "yes").focus();
};

// The app needs something from the person first, or it is busy with a language.
window.onTranslateStep = (step) => {
  if (step) step.url = appState.tabs.find((t) => t.id === step.tab)?.url;
  translateStep = step;
  const tab = frontTab();
  const isHere = translateCard.classList.contains("open") && stepHere(tab);
  if (step?.step === "failed" && !isHere) {
    window.onToast(step.message);
    translateStep = null;
  }
  syncTranslate();
  if (isHere) drawTranslate(true);
};

translateBtn.addEventListener("click", () => window.openTranslate());
for (const name of ["from", "to"]) {
  translateEl(name).addEventListener("change", () => {
    translateStep = null;
    drawTranslate();
  });
}
translateEl("yes").addEventListener("click", () => {
  const tab = frontTab();
  const isAgreed = stepHere(tab)?.step === "ask" || stepHere(tab)?.agreed === true;
  sendIpc({ type: "translate_page", id: tab.id, from: translateEl("from").value, to: translateEl("to").value, download: isAgreed });
  if (!isAgreed) translateStep = null;
});
translateEl("original").addEventListener("click", () => {
  sendIpc({ type: "show_original", id: frontTab().id });
  closePop();
});

// ---- The workers ----
const translators = new Map();
const TRANSLATE_FILES = navigator.userAgent.includes("Windows") ? "http://zivar-translate.localhost/" : "zivar-translate://localhost/";

async function translateFile(path, kind) {
  const answer = await fetch(TRANSLATE_FILES + path);
  if (!answer.ok) throw new Error(path);
  return answer[kind]();
}

function translatorFor(models) {
  const key = models.map((model) => `${model.from}-${model.to}`).join();
  if (translators.has(key)) return translators.get(key);
  const translator = { jobs: new Map(), last: 0, worker: null, timer: 0 };
  translators.set(key, translator);
  translator.stop = () => {
    clearTimeout(translator.timer);
    translator.worker?.terminate();
    if (translators.get(key) === translator) translators.delete(key);
  };
  translator.fail = () => {
    translator.stop();
    const tabs = new Set([...translator.jobs.values()].map((job) => job.tab));
    translator.jobs.clear();
    for (const id of tabs) sendIpc({ type: "show_original", id });
    window.onToast(tr("The translation stopped. Try it again."));
  };
  translator.ready = start(translator, models);
  translator.ready.catch(translator.fail);
  return translator;
}

async function start(translator, models) {
  const [code, wasm, ...files] = await Promise.all([
    translateFile("worker.js", "blob"),
    translateFile("engine.wasm", "arrayBuffer"),
    ...models.map(async (model) => Object.fromEntries(await Promise.all(
      model.kinds.map(async (kind) => [kind, await translateFile(`${model.from}-${model.to}/${kind}`, "arrayBuffer")])))),
  ]);
  const address = URL.createObjectURL(code);
  const worker = translator.worker = new Worker(address);
  await new Promise((resolve, reject) => {
    worker.onerror = reject;
    worker.onmessage = ({ data }) => data.ready ? resolve() : reject(new Error(data.failed));
    const parts = models.map(({ from, to, name }, at) => ({ from, to, name, files: files[at] }));
    worker.postMessage({ wasm, models: parts }, [wasm, ...files.flatMap((set) => Object.values(set))]);
  });
  URL.revokeObjectURL(address);
  worker.onerror = translator.fail;
  worker.onmessage = ({ data }) => {
    if (data.failed) return translator.fail();
    const job = translator.jobs.get(data.id);
    translator.jobs.delete(data.id);
    if (job) sendIpc({ type: "translated", id: job.tab, token: job.token, batch: job.batch, lines: data.lines });
    // The engine holds a lot of memory, so it goes when nobody needs it.
    clearTimeout(translator.timer);
    if (!translator.jobs.size) translator.timer = setTimeout(translator.stop, TRANSLATOR_IDLE);
  };
}

window.onTranslate = ({ models, lines, ...job }) => {
  const translator = translatorFor(models);
  clearTimeout(translator.timer);
  const id = ++translator.last;
  translator.jobs.set(id, job);
  translator.ready.then(() => translator.worker.postMessage({ id, lines }), () => {});
};
