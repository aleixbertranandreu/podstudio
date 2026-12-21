import { describe, expect, it, vi } from "vitest";
import type Stripe from "stripe";
import { claim, ClaimError, licensesForEmail, type SessionSource } from "../lib/issue.js";
import { encodeLicense, publicKeyBase64, signingKeyFromSeed, verifyLicense } from "../lib/license.js";
import { licenseEmail } from "../lib/email.js";

// Same throwaway seed as the Rust tests (`[7u8; 32]`). Never the production key.
const key = signingKeyFromSeed(Buffer.alloc(32, 7).toString("base64"));
const PRO = "prod_pro";

function session(overrides: Partial<Stripe.Checkout.Session> = {}): Stripe.Checkout.Session {
  return {
    id: "cs_test_a1b2c3d4e5f6g7h8",
    created: 1_790_000_000,
    status: "complete",
    payment_status: "paid",
    customer_details: { email: "ada@example.com", name: "Ada Lovelace" },
    line_items: { data: [{ price: { product: PRO } }] },
    ...overrides,
  } as unknown as Stripe.Checkout.Session;
}

function stripeWith(...sessions: Stripe.Checkout.Session[]): SessionSource {
  return {
    checkout: {
      sessions: {
        retrieve: vi.fn(async (id: string) => {
          const found = sessions.find((s) => s.id === id);
          if (!found) throw new Error("No such checkout.session");
          return found;
        }),
        list: vi.fn(async () => ({ data: sessions })),
      },
    },
  };
}

describe("claim", () => {
  it("issues a verifiable license for a paid Pro checkout", async () => {
    const issued = await claim(stripeWith(session()), "cs_test_a1b2c3d4e5f6g7h8", PRO, key);
    expect(issued.name).toBe("Ada Lovelace");
    expect(issued.license.startsWith("PS2-")).toBe(true);
    expect(verifyLicense(issued.license, key)).toEqual({
      v: 1,
      lid: "cs_test_a1b2c3d4e5f6g7h8",
      name: "Ada Lovelace",
      email: "ada@example.com",
      product: "pro",
      major: 2,
      iat: 1_790_000_000,
    });
  });

  it("is deterministic, so claiming twice gives the same key", async () => {
    const stripe = stripeWith(session());
    const a = await claim(stripe, "cs_test_a1b2c3d4e5f6g7h8", PRO, key);
    const b = await claim(stripe, "cs_test_a1b2c3d4e5f6g7h8", PRO, key);
    expect(a.license).toBe(b.license);
  });

  it("waits for unpaid sessions (409, the page retries)", async () => {
    const stripe = stripeWith(session({ payment_status: "unpaid" }));
    await expect(claim(stripe, "cs_test_a1b2c3d4e5f6g7h8", PRO, key)).rejects.toMatchObject({ status: 409 });
  });

  it("refuses purchases of other products", async () => {
    const other = session({ line_items: { data: [{ price: { product: "prod_other" } }] } as never });
    await expect(claim(stripeWith(other), other.id, PRO, key)).rejects.toMatchObject({ status: 404 });
  });

  it("rejects malformed ids without calling Stripe", async () => {
    const stripe = stripeWith(session());
    for (const bad of ["", "cs_test_", "pi_123", "cs_live_abc/../x", "cs_test_a1b2c3d4e5f6g7h8?x=1"]) {
      await expect(claim(stripe, bad, PRO, key)).rejects.toBeInstanceOf(ClaimError);
    }
    expect(stripe.checkout.sessions.retrieve).not.toHaveBeenCalled();
  });

  it("answers 404 for unknown sessions", async () => {
    await expect(claim(stripeWith(), "cs_live_zzzzzzzzzzzzzzzz", PRO, key)).rejects.toMatchObject({ status: 404 });
  });
});

describe("licensesForEmail", () => {
  it("returns only paid Pro purchases", async () => {
    const stripe = stripeWith(
      session(),
      session({ id: "cs_test_unpaid000000001", payment_status: "unpaid" }),
      session({ id: "cs_test_other0000000001", line_items: { data: [{ price: { product: "prod_x" } }] } as never }),
    );
    const found = await licensesForEmail(stripe, "ada@example.com", PRO, key);
    expect(found).toHaveLength(1);
  });
});

describe("license format", () => {
  it("rejects tampered payloads", () => {
    const license = encodeLicense(
      { v: 1, lid: "x", name: "A", email: "a@b.c", product: "pro", major: 2, iat: 1 },
      key,
    );
    const [, rest] = license.split("PS2-");
    const [payload, sig] = rest!.split(".");
    const forged = Buffer.from(Buffer.from(payload!, "base64url").toString().replace('"A"', '"B"')).toString("base64url");
    expect(verifyLicense(`PS2-${forged}.${sig}`, key)).toBeNull();
  });

  it("derives the same public key as the Rust tool", () => {
    // `podstudio-license pubkey` with PODSTUDIO_SIGNING_KEY = base64([7; 32]).
    expect(publicKeyBase64(key)).toBe(RUST_PUBKEY_FOR_SEED_7);
  });

  it("verifies a license signed by the Rust tool", () => {
    expect(verifyLicense(RUST_LICENSE_FOR_SEED_7, key)?.name).toBe("Rust Interop");
  });

  it("escapes buyer names in emails", () => {
    const { html } = licenseEmail([{ license: "PS2-x.y", name: "<script>", email: "a@b.c" }]);
    expect(html).not.toContain("<script>");
  });
});

const RUST_PUBKEY_FOR_SEED_7 = "6kpsY+KcUgq+9VB7Ey7F+ZVHdq6+vnuSQh7qaRRG0iw=";
const RUST_LICENSE_FOR_SEED_7 =
  "PS2-eyJ2IjoxLCJsaWQiOiJtYW51YWxfaW50ZXJvcCIsIm5hbWUiOiJSdXN0IEludGVyb3AiLCJlbWFpbCI6ImludGVyb3BAZXhhbXBsZS5jb20iLCJwcm9kdWN0IjoicHJvIiwibWFqb3IiOjIsImlhdCI6MTc5Nzg3NjgyMX0.A91vfGPrujBvdH7ZAZiWmwYc-PyGVOruecJuEMz4YDwsxVDK4uj0ZvuCsTxA5uWL2BwyTCJRXHScYAEnkEriAw";
