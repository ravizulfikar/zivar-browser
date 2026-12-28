// Tells Zivar the language of a page, so that it can offer a translation. It sends only the code
// of the language, such as "en", and nothing of the text.
(() => {
  "use strict";
  const post = window.ipc.postMessage.bind(window.ipc);
  const words = {
    en: "the of and to in is that for it with as was on are this by from have not you your",
    id: "yang dan di untuk dengan ini itu dari pada adalah tidak akan juga oleh karena bisa kami kamu anda lebih telah sudah",
    ms: "yang dan di untuk dengan ini itu dari pada ialah tidak akan juga oleh kerana boleh kami anda lebih telah ianya",
    es: "el la los de que y en un una por con para las del se no su es al como más",
    pt: "o a os de que e em um uma por com para as do da não se no na é mais",
    fr: "le la les de des et en un une que est pour dans qui sur pas au du ce avec plus",
    de: "der die das und in den von zu mit sich des auf für ist im dem nicht ein eine als auch",
    it: "il la di che e un una per in del non con le si della sono i gli da al più",
    nl: "de het een en van in is dat op te voor met zijn niet aan er ook als bij om deze",
    sv: "och att det i en som är av för på med den till inte har de ett om men var",
    da: "og at det i en som er af for på med den til ikke har de et om men var",
    nb: "og at det i en som er av for på med den til ikke har de et om men var",
    fi: "ja on ei se että oli hän mutta kun niin myös tai ovat joka sen kuin ole mukaan",
    pl: "i w na z do się nie jest to że o jak dla przez od po są ale oraz tym",
    cs: "a v na se je že z do o k s za by ale jako pro jsou po podle také",
    ro: "și de în a la cu pe că nu din este pentru o un care mai sunt au fi se",
    hu: "a az és hogy nem egy is ez volt meg de csak van mint már ha vagy el lesz még",
    tr: "ve bir bu için ile da de çok daha olarak olan gibi ne en kadar sonra var ancak değil ise",
    vi: "và của là có không được cho với các một trong những người này khi đã từ đến để về",
    tl: "ang ng sa na mga at ay ito para si hindi niya nang kung may ni siya ko mo lang",
  };
  const scripts = [["ja", /[\u3040-\u30ff]/g, 0.05], ["ko", /[\uac00-\ud7af]/g, 0.2], ["zh", /[\u4e00-\u9fff]/g, 0.2], ["th", /[\u0e00-\u0e7f]/g, 0.3],
    ["el", /[\u0370-\u03ff]/g, 0.3], ["he", /[\u0590-\u05ff]/g, 0.3], ["ar", /[\u0600-\u06ff]/g, 0.3], ["hi", /[\u0900-\u097f]/g, 0.3], ["bn", /[\u0980-\u09ff]/g, 0.3],
    ["gu", /[\u0a80-\u0aff]/g, 0.3], ["ta", /[\u0b80-\u0bff]/g, 0.3], ["te", /[\u0c00-\u0c7f]/g, 0.3], ["kn", /[\u0c80-\u0cff]/g, 0.3], ["ml", /[\u0d00-\u0d7f]/g, 0.3], ["ru", /[\u0400-\u04ff]/g, 0.3]];
  // Languages that share a script. Here only the page itself knows which one it is.
  const alike = { ar: ["ar", "fa", "ur", "ug"], hi: ["hi", "mr"], ru: ["ru", "uk", "be", "bg", "sr"], zh: ["zh-Hans", "zh-Hant"] };

  const known = (tag) => {
    const [code, ...rest] = (tag || "").toLowerCase().split(/[-_]/);
    if (code === "zh") return rest.some((part) => ["hant", "tw", "hk", "mo"].includes(part)) ? "zh-Hant" : "zh-Hans";
    return { no: "nb", fil: "tl", iw: "he", in: "id" }[code] || (/^[a-z]{2}$/.test(code) ? code : "");
  };

  function detect() {
    let text = "";
    const walk = document.createTreeWalker(document.body || document.documentElement, NodeFilter.SHOW_TEXT);
    for (let looked = 0; text.length < 4000 && looked < 3000 && walk.nextNode(); looked++) {
      const { data, parentElement } = walk.currentNode;
      if (data.trim().length > 15 && parentElement && !/^(script|style|noscript|code|pre|textarea|template)$/i.test(parentElement.tagName)) text += data.trim() + " ";
    }
    const told = known(document.documentElement.lang || document.querySelector("meta[http-equiv='content-language' i]")?.content);
    const letters = (text.match(/\p{L}/gu) || []).length;
    if (letters < 60) return told;
    for (const [code, letter, share] of scripts) {
      if ((text.match(letter) || []).length / letters < share) continue;
      const group = alike[code];
      if (!group) return code;
      return group.includes(told) ? told : group[0];
    }
    const counts = new Map();
    for (const word of text.toLowerCase().match(/\p{L}+/gu) || []) counts.set(word, (counts.get(word) || 0) + 1);
    const total = [...counts.values()].reduce((a, b) => a + b, 0);
    const scores = Object.entries(words)
      .map(([code, list]) => [code, list.split(" ").reduce((sum, word) => sum + (counts.get(word) || 0), 0) / total])
      .sort((a, b) => b[1] - a[1]);
    const [[best, score], [, second]] = scores;
    // Close relatives, such as Danish and Norwegian: what the page says decides.
    const near = scores.filter(([, value]) => value > 0.08 && value >= score * 0.85).map(([code]) => code);
    if (near.includes(told)) return told;
    if (score > 0.12 && score > second * 1.15) return best;
    if (score > 0.12 && !words[told]) return told || best;
    return told || (score > 0.12 ? best : "");
  }

  // Many pages bring their text only after they opened.
  function tell(again) {
    if (window.__zvTranslate) return;
    const language = detect();
    if (!language && again) return setTimeout(tell, 3000, false);
    post(JSON.stringify({ type: "page_language", language }));
  }
  const settled = () => setTimeout(tell, 500, true);
  if (document.readyState === "loading") document.addEventListener("DOMContentLoaded", settled, { once: true });
  else settled();
  // A page that comes back as it was left still has its translation, but Zivar starts anew.
  window.addEventListener("pageshow", ({ persisted }) => {
    if (!persisted) return;
    window.__zvTranslate?.stop();
    settled();
  });
})();
