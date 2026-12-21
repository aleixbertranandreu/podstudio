import Stripe from "stripe";
import type { KeyObject } from "node:crypto";
import { signingKeyFromSeed } from "./license.js";

function required(name: string): string {
  const value = process.env[name];
  if (!value) throw new Error(`Missing environment variable ${name}`);
  return value;
}

let cached: { stripe: Stripe; key: KeyObject; proProductId: string } | undefined;

/** Stripe client, signing key and Pro product id, created once per instance. */
export function services() {
  cached ??= {
    stripe: new Stripe(required("STRIPE_SECRET_KEY")),
    key: signingKeyFromSeed(required("LICENSE_SIGNING_KEY")),
    proProductId: required("STRIPE_PRO_PRODUCT_ID"),
  };
  return cached;
}

export const json = (body: unknown, status = 200) =>
  Response.json(body, { status, headers: { "Cache-Control": "no-store" } });
