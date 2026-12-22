// "Click'n'Load": how sites hand a list of links to a download manager. They send a
// form to an address on this computer, http://127.0.0.1:9666/flash/... Nobody has to
// listen there: background.js reads the form before it leaves the browser. Pure
// thinking, tested in way.test.mjs.

/** Where sites send it. */
export const ADDRESSES = ["http://127.0.0.1:9666/flash/*", "http://localhost:9666/flash/*"];

const first = (form, name) => {
  const v = form?.[name];
  return typeof (Array.isArray(v) ? v[0] : v) === "string" ? (Array.isArray(v) ? v[0] : v) : "";
};
const bytes = (hex) => Uint8Array.from(hex.match(/../g), (h) => parseInt(h, 16));
const lines = (text) =>
  text
    .replace(/\0+/g, "")
    .split(/[\r\n]+/)
    .map((l) => l.trim())
    .filter((l) => /^(https?:\/\/|magnet:\?)\S+$/i.test(l));

/**
 * The links in such a form. `form`: what webRequest calls formData. Two ways exist: a
 * plain list, and one that is locked with a key that comes along.
 */
export async function linksIn(form) {
  const plain = lines(first(form, "urls"));
  if (plain.length) return plain;
  const locked = first(form, "crypted").replace(/\s/g, "+");
  // The key is inside a small script. It is only read, never run.
  const key = /["']([0-9a-f]{32})["']/i.exec(first(form, "jk"))?.[1] ?? "";
  if (!locked || !key) return [];
  try {
    const data = Uint8Array.from(atob(locked), (c) => c.charCodeAt(0));
    if (!data.length || data.length % 16) return [];
    const raw = bytes(key);
    const k = await crypto.subtle.importKey("raw", raw, "AES-CBC", false, ["encrypt", "decrypt"]);
    // These texts end with zeros, but browsers insist on another ending. One more
    // block, made to follow the last one, is that ending.
    const end = await crypto.subtle.encrypt({ name: "AES-CBC", iv: data.slice(-16) }, k, new Uint8Array(0));
    const whole = new Uint8Array(data.length + 16);
    whole.set(data);
    whole.set(new Uint8Array(end), data.length);
    const open = await crypto.subtle.decrypt({ name: "AES-CBC", iv: raw }, k, whole);
    return lines(new TextDecoder().decode(open));
  } catch {
    return [];
  }
}

/** What to call the list: the name of the package, or the page it came from. */
export function packageOf(form, title) {
  const name = first(form, "package") || first(form, "packages") || title || "";
  return name.replace(/\s+/g, " ").trim().slice(0, 200);
}
