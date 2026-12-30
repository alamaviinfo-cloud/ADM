// The phone's side of `crates/prism-core/src/phone.rs`: seals a link so that only the computer
// whose code was scanned can open it, and names the two mailboxes at the relay.

const text = new TextEncoder();

export function toB64(bytes) {
  let s = '';
  for (const b of bytes) s += String.fromCharCode(b);
  return btoa(s).replace(/\+/g, '-').replace(/\//g, '_').replace(/=+$/, '');
}

export function fromB64(s) {
  return Uint8Array.from(atob(s.replace(/-/g, '+').replace(/_/g, '/')), (c) => c.charCodeAt(0));
}

const keyOf = (key) => crypto.subtle.importKey('raw', fromB64(key), 'AES-GCM', false, ['encrypt', 'decrypt']);

/** `purpose`: "link" (phone to computer) or "answer" (back). */
export async function seal(key, purpose, value, iv = crypto.getRandomValues(new Uint8Array(12))) {
  const data = await crypto.subtle.encrypt({ name: 'AES-GCM', iv, additionalData: text.encode(purpose) }, await keyOf(key), text.encode(JSON.stringify(value)));
  const all = new Uint8Array(12 + data.byteLength);
  all.set(iv);
  all.set(new Uint8Array(data), 12);
  return toB64(all);
}

export async function open(key, purpose, sealed) {
  const all = fromB64(sealed.trim());
  const data = await crypto.subtle.decrypt({ name: 'AES-GCM', iv: all.slice(0, 12), additionalData: text.encode(purpose) }, await keyOf(key), all.slice(12));
  return JSON.parse(new TextDecoder().decode(data));
}

export async function topic(key, purpose) {
  const hash = new Uint8Array(await crypto.subtle.digest('SHA-256', text.encode(`adm-${purpose}:${key}`)));
  return 'adm' + [...hash.slice(0, 16)].map((b) => b.toString(16).padStart(2, '0')).join('');
}

/** The first address in what another app shared ("Look at this! https://…"). */
export function linkIn(shared) {
  const found = /(?:https?:\/\/|magnet:\?)[^\s<>"]+/i.exec(shared ?? '');
  // A bracket or full stop of the sentence around it.
  return found ? found[0].replace(/[.,;:!?'”’»]+$/, '').replace(/^([^(]*)\)$/, '$1') : '';
}
