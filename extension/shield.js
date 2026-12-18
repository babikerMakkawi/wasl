// The ad shield, inside the page itself: pop-ups that nobody asked for do not
// open. Only on sites where the person switched it on. There are three ways to
// open one: window.open, a click made by a script, and a form sent by a script.
(() => {
  const MARK = Symbol.for("thrust-shield");
  if (window[MARK]) return;
  Object.defineProperty(window, MARK, { value: true });

  const site = (h) => h.split(".").slice(-2).join(".");
  const own = site(location.hostname || "x");
  /** Somewhere else on the web? Pop-ups of the site itself are left alone. */
  const away = (url) => {
    try {
      const u = new URL(url || "about:blank", document.baseURI);
      return !/^https?:$/.test(u.protocol) || site(u.hostname) !== own;
    } catch {
      return true;
    }
  };
  const tell = (url) => document.dispatchEvent(new CustomEvent("thrust-popup", { detail: String(url ?? "") }));

  // Pages check whether their pop-up is there; this one looks alive.
  const decoy = () => {
    const w = { closed: false, opener: null, focus() {}, blur() {}, postMessage() {}, moveTo() {}, resizeTo() {} };
    w.close = () => (w.closed = true);
    w.location = { href: "about:blank", assign() {}, replace() {} };
    w.document = { write() {}, writeln() {}, open() {}, close() {}, body: null };
    return w;
  };
  const open = window.open;
  window.open = function (url, ...rest) {
    if (!away(url)) return open.call(this, url, ...rest);
    tell(url);
    return decoy();
  };

  const opens = (target) => target && !/^_(self|parent|top)$/i.test(target);
  const stops = (a) => a instanceof HTMLAnchorElement && opens(a.target) && away(a.href);
  const click = HTMLElement.prototype.click;
  HTMLElement.prototype.click = function () {
    if (stops(this)) return tell(this.href);
    return click.call(this);
  };
  const dispatch = EventTarget.prototype.dispatchEvent;
  EventTarget.prototype.dispatchEvent = function (e) {
    if (e?.type === "click" && !e.isTrusted && stops(this)) {
      tell(this.href);
      return false;
    }
    return dispatch.call(this, e);
  };
  for (const name of ["submit", "requestSubmit"]) {
    const send = HTMLFormElement.prototype[name];
    HTMLFormElement.prototype[name] = function (...a) {
      if (opens(this.target) && away(this.action)) return tell(this.action);
      return send.apply(this, a);
    };
  }
})();
