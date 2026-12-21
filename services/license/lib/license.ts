/**
 * PodStudio license signing. Must stay byte-compatible with
 * `crates/podstudio-core/src/entitlements.rs`:
 *   PS2-<base64url(payload JSON)>.<base64url(Ed25519 signature of those bytes)>
 */
import { createPrivateKey, createPublicKey, sign, verify, type KeyObject } from "node:crypto";

export const LICENSE_PREFIX = "PS2-";
export const LICENSED_MAJOR = 2;

export interface LicensePayload {
  v: 1;
  /** License id: the Stripe Checkout Session id. */
  lid: string;
  name: string;
  email: string;
  product: "pro";
  major: number;
  /** Issued at, unix seconds. */
  iat: number;
}

// PKCS#8 DER prefix for a raw 32-byte Ed25519 seed (RFC 8410).
const PKCS8_ED25519_PREFIX = Buffer.from("302e020100300506032b657004220420", "hex");

/** Builds the signing key from the base64 seed stored in `LICENSE_SIGNING_KEY`. */
export function signingKeyFromSeed(seedBase64: string): KeyObject {
  const seed = Buffer.from(seedBase64.trim(), "base64");
  if (seed.length !== 32) throw new Error("LICENSE_SIGNING_KEY must be a base64 32-byte Ed25519 seed");
  return createPrivateKey({ key: Buffer.concat([PKCS8_ED25519_PREFIX, seed]), format: "der", type: "pkcs8" });
}

const b64url = (buf: Buffer) => buf.toString("base64url");

export function encodeLicense(payload: LicensePayload, key: KeyObject): string {
  const bytes = Buffer.from(JSON.stringify(payload), "utf8");
  const signature = sign(null, bytes, key);
  return `${LICENSE_PREFIX}${b64url(bytes)}.${b64url(signature)}`;
}

/** Verifies a license with the public half of `key` (used by tests and self-checks). */
export function verifyLicense(license: string, key: KeyObject): LicensePayload | null {
  const body = license.replace(/\s+/g, "");
  if (!body.startsWith(LICENSE_PREFIX)) return null;
  const [payloadB64, sigB64] = body.slice(LICENSE_PREFIX.length).split(".");
  if (!payloadB64 || !sigB64) return null;
  const bytes = Buffer.from(payloadB64, "base64url");
  const ok = verify(null, bytes, createPublicKey(key), Buffer.from(sigB64, "base64url"));
  return ok ? (JSON.parse(bytes.toString("utf8")) as LicensePayload) : null;
}

/** Raw 32-byte public key, base64 (matches `podstudio-license pubkey`). */
export function publicKeyBase64(key: KeyObject): string {
  const spki = createPublicKey(key).export({ format: "der", type: "spki" });
  return Buffer.from(spki.subarray(spki.length - 32)).toString("base64");
}
