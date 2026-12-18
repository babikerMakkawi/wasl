// Inside the page itself: sites that change from film to film without loading a new
// page get their lists as data. This only reads along, and changes nothing. Texts
// with a list in them go to `player.js`, which keeps it until somebody wants the
// film. (A browser puts each file into a page once, so this one stands alone.)
(() => {
  if (window[Symbol.for("thrust-tap")]) return;
  Object.defineProperty(window, Symbol.for("thrust-tap"), { value: true });
  const look = (text) => {
    // Nearly all answers end here.
    if (typeof text !== "string" || text.length > 12_000_000 || !/u003[cC]MPD|<MPD/.test(text)) return;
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
})();
