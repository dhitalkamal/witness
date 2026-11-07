// runs inside the page. record() plays the part of a recorder tool (point at
// the version, save locators); replay() tries to find it again later.
// three locator kinds: css_path (codegen-style chain), css_short (leaf only),
// fp (witness-style fingerprint scored against every version-shaped element).
const __exp = (() => {
  const SKIP = new Set(["SCRIPT", "STYLE", "NOSCRIPT", "TEMPLATE", "TITLE", "HEAD"]);
  const VER_ANY = /(^|[^\w.])v?\d+(\.\d+)+(?![\w.]*\d)/;
  const verRe = (v) => new RegExp("(^|[^\\w.])v?" + v.replace(/\./g, "\\.") + "(?![\\w]|\\.\\d)");
  const verOf = (el) => { const m = el.textContent.match(/\d+(\.\d+)+/); return m ? m[0] : null; };
  const classes = (el) => (typeof el.className === "string" ? el.className.trim().split(/\s+/).filter(Boolean) : []);
  // ids holding digits are usually generated or contain the version itself
  const goodId = (el) => el.id && !/\d/.test(el.id);

  // parent elements of text nodes that pass the test, in document order
  function textHosts(test) {
    const out = [], seen = new Set();
    const w = document.createTreeWalker(document.body || document.documentElement, NodeFilter.SHOW_TEXT);
    let n;
    while ((n = w.nextNode())) {
      const p = n.parentElement;
      if (!p || SKIP.has(p.tagName) || seen.has(p)) continue;
      if (test(n.nodeValue)) { seen.add(p); out.push(p); }
    }
    return out;
  }

  function seg(el, maxCls) {
    const tag = el.tagName.toLowerCase();
    if (goodId(el)) return tag + "#" + CSS.escape(el.id);
    return tag + classes(el).slice(0, maxCls).map((c) => "." + CSS.escape(c)).join("");
  }
  const sig = (el) => (el ? { tag: el.tagName.toLowerCase(), id: goodId(el) ? el.id : "", classes: classes(el) } : null);

  function record(versions) {
    const res = versions.map(verRe);
    const hosts = textHosts((t) => res.some((r) => r.test(t)));
    // prefer the first hit inside <main>, like a person pointing at the header
    const main = document.querySelector("main");
    const el = (main && hosts.find((h) => main.contains(h))) || hosts[0];
    if (!el) return null;
    const path = [];
    for (let e = el, i = 0; i < 4 && e && e !== document.body; i++, e = e.parentElement) path.unshift(seg(e, 2));
    let short;
    if (goodId(el)) short = seg(el, 0);
    else if (classes(el).length) short = seg(el, 99);
    else short = seg(el.parentElement, 99) + " > " + el.tagName.toLowerCase();
    const p = el.parentElement;
    return {
      css_path: path.join(" > "),
      css_short: short,
      fp: { ...sig(el), parent: sig(p), gparent: sig(p && p.parentElement) },
      text: el.textContent.trim().slice(0, 200),
    };
  }

  function sim(a, b) {
    if (!a || !b) return 0;
    let s = a.tag === b.tag ? 1 : 0;
    if (a.id && a.id === b.id) s += 2;
    const A = new Set(a.classes), B = new Set(b.classes), union = new Set([...A, ...B]).size;
    if (union) s += (2 * [...A].filter((c) => B.has(c)).length) / union;
    return s;
  }
  const selfMax = (a) => (a ? 1 + (a.id ? 2 : 0) + (a.classes.length ? 2 : 0) : 0);

  function replayFp(fp) {
    const max = selfMax(fp) + 0.6 * selfMax(fp.parent) + 0.3 * selfMax(fp.gparent);
    const score = (el) => {
      const p = el.parentElement, g = p && p.parentElement;
      return (sim(fp, sig(el)) + 0.6 * sim(fp.parent, sig(p)) + 0.3 * sim(fp.gparent, sig(g))) / max;
    };
    const cands = textHosts((t) => VER_ANY.test(t)).map((el) => ({ el, s: score(el) })).sort((a, b) => b.s - a.s);
    const top = cands[0], second = cands[1];
    if (!top || top.s < 0.5) return { matched: false, reason: "not found", score: top ? top.s : 0 };
    // two near-equal candidates showing different numbers: refuse to guess
    if (second && top.s - second.s < 0.1 && verOf(second.el) !== verOf(top.el)) {
      return { matched: false, reason: "ambiguous", score: top.s };
    }
    return { matched: true, text: top.el.textContent.trim().slice(0, 200), score: top.s };
  }

  function replay(kind, rec) {
    if (kind === "fp") return replayFp(rec.fp);
    let el = null;
    try { el = document.querySelector(rec[kind]); } catch (e) { return { matched: false, reason: "bad selector" }; }
    return el ? { matched: true, text: el.textContent.trim().slice(0, 200) } : { matched: false, reason: "not found" };
  }

  const pageInfo = () => ({ title: document.title, text: document.body ? document.body.innerText : "" });

  return { record, replay, pageInfo };
})();
