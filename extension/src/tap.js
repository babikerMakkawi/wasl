// Inside the page itself: sites that change from film to film without loading a new
// page get their lists and posts as data. This only reads along, and changes nothing. Texts
// with one in them go to `player.js`, which keeps it until somebody wants the
// film. (A browser puts each file into a page once, so this one stands alone.)
(() => {
  if (window[Symbol.for("thrust-tap")]) return;
  Object.defineProperty(window, Symbol.for("thrust-tap"), { value: true });
  const look = (text) => {
    // Nearly all answers end here.
    if (typeof text !== "string" || text.length > 12_000_000 || !/u003[cC]MPD|<MPD|"(carousel_media|video_versions|image_versions2|imagePost|bitrateInfo)"/.test(text)) return;
    document.dispatchEvent(new CustomEvent("thrust-list", { detail: text }));
  };

  const send = XMLHttpRequest.prototype.send;
  XMLHttpRequest.prototype.send = function (...a) {
    this.addEventListener("load", () => {
      try {
        if (this.responseType === "" || this.responseType === "text") look(this.responseText);
      } catch {
        /* not ours to worry about */
      }
    });
    return send.apply(this, a);
  };

  const get = window.fetch;
  window.fetch = function (...a) {
    const answer = get.apply(this, a);
    answer.then(
      (r) => {
        const type = r.headers.get("content-type") ?? "";
        const size = Number(r.headers.get("content-length") ?? 0);
        if (r.ok && /json|javascript|dash\+xml/.test(type) && size < 12_000_000) r.clone().text().then(look, () => {});
      },
      () => {},
    );
    return answer;
  };

  // ---- whose is this video or picture? Many pages are made with React, which keeps
  // beside every element what it was made of. Only our own script asks, for one element.
  /** From the inside out, as it is now: React keeps an older picture of everything too. */
  function around(el) {
    let key;
    for (; el && !key; el = key ? el : el.parentElement) key = Object.keys(el).find((k) => k.startsWith("__reactFiber$"));
    const chain = [];
    for (let f = el?.[key]; f && chain.length < 3000; f = f.return) chain.push(f);
    let now = chain.at(-1)?.stateNode?.current;
    for (let i = chain.length - 2; now && i >= 0; i--) {
      let c = now.child;
      while (c && c !== chain[i] && c !== chain[i].alternate) c = c.sibling;
      if (!c) break;
      chain[i] = now = c;
    }
    return chain;
  }
  const ID = /^(?:[A-Z]+_)?\d{15,}(?:_\d+)?$/;
  const isPost = (o) => o.imagePost?.images || o.video?.playAddr || o.video?.bitrateInfo || o.carousel_media || o.video_versions || o.image_versions2;
  function whose(el) {
    const out = { ids: [], manifest: undefined, post: undefined };
    let steps = 20_000;
    const look = (o, deep) => {
      if (!o || typeof o !== "object" || Array.isArray(o) || o instanceof Node || out.post || --steps < 0) return;
      if (typeof o.__id === "string" && ID.test(o.__id)) out.ids.push(o.__id);
      if (deep && isPost(o)) return void (out.post = JSON.stringify(o));
      for (const [k, v] of Object.entries(o)) {
        if (typeof v === "string") {
          if (v.length < 60 && ID.test(v)) out.ids.push(v);
          else if (!out.manifest && v.includes("<MPD")) out.manifest = v;
        } else if (deep < 3 && k !== "children" && k[0] !== "_") look(v, deep + 1);
      }
    };
    for (const f of around(el).slice(0, 150)) {
      try {
        look(f.memoizedProps, 0);
      } catch {
        /* some things do not want to be read */
      }
      if (out.post || out.ids.length > 40) break;
    }
    return out;
  }
  document.addEventListener("thrust-who", (e) => {
    let said = {};
    try {
      said = whose(e.target);
    } catch {
      /* then nobody knows */
    }
    document.dispatchEvent(new CustomEvent("thrust-whose", { detail: JSON.stringify(said) }));
  });
})();
