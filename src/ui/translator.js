// Runs Mozilla's translation engine in a worker of Zivar's window, see src/translate. The engine
// itself comes before this. It has no address to send anything to: the files it needs arrive as
// messages, and so do the texts.
let engine = null;
let models = [];
let service = null;

const ALIGNMENT = { model: 256, lex: 64, vocab: 64, srcvocab: 64, trgvocab: 64 };
const SETTINGS = {
  "beam-size": "1", normalize: "1.0", "word-penalty": "0", "max-length-break": "128", "mini-batch-words": "1024", workspace: "128",
  "max-length-factor": "2.0", "skip-cost": "true", "cpu-threads": "0", quiet: "true", "quiet-translation": "true", alignment: "soft",
};

function startEngine(wasmBinary) {
  return new Promise((resolve, reject) => {
    const bergamot = loadBergamot({
      INITIAL_MEMORY: 41943040,
      print() {},
      printErr() {},
      onAbort: () => reject(new Error("The engine did not start")),
      onRuntimeInitialized: () => Promise.resolve().then(() => resolve(bergamot)),
      wasmBinary,
    });
  });
}

function makeModel({ from, to, name, files }) {
  const memory = {};
  for (const [kind, bytes] of Object.entries(files)) {
    memory[kind] = new engine.AlignedMemory(bytes.byteLength, ALIGNMENT[kind]);
    memory[kind].getByteArrayView().set(new Uint8Array(bytes));
  }
  const words = new engine.AlignedMemoryList();
  if (memory.vocab) words.push_back(memory.vocab);
  else {
    words.push_back(memory.srcvocab);
    words.push_back(memory.trgvocab);
  }
  const precision = name.endsWith("intgemm8.bin") ? "int8shiftAll" : "int8shiftAlphaAll";
  const config = Object.entries({ ...SETTINGS, "gemm-precision": precision }).map(([key, value]) => `            ${key}: ${value}\n`).join("");
  return new engine.TranslationModel(from, to, `\n${config}            `, memory.model, memory.lex ?? null, words, null);
}

function translate(lines) {
  // The engine does not take empty lines.
  const full = lines.map((line, at) => at).filter((at) => lines[at].trim());
  const answer = lines.map(() => "");
  if (!full.length) return answer;
  const messages = new engine.VectorString();
  const options = new engine.VectorResponseOptions();
  let responses;
  try {
    for (const at of full) {
      messages.push_back(lines[at]);
      options.push_back({ qualityScores: false, alignment: true, html: true });
    }
    responses = models.length === 1
      ? service.translate(models[0], messages, options)
      : service.translateViaPivoting(models[0], models[1], messages, options);
    full.forEach((at, index) => { answer[at] = responses.get(index).getTranslatedText(); });
    return answer;
  } finally {
    messages.delete();
    options.delete();
    responses?.delete();
  }
}

self.onmessage = async ({ data }) => {
  try {
    if (data.wasm) {
      engine = await startEngine(data.wasm);
      service = new engine.BlockingService({ cacheSize: 0 });
      models = data.models.map(makeModel);
      return self.postMessage({ ready: true });
    }
    let lines;
    try {
      lines = translate(data.lines);
    } catch {
      // One broken line must not take the others with it.
      lines = data.lines.map((line) => { try { return translate([line])[0]; } catch { return ""; } });
    }
    self.postMessage({ id: data.id, lines });
  } catch (error) {
    self.postMessage({ failed: String(error?.message || error) });
  }
};
