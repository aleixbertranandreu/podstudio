/**
 * Turns a paid Stripe Checkout Session into a PodStudio Pro license.
 * Stateless and deterministic: the same session always yields the same
 * license, so claiming twice (page reload, email + page) is harmless.
 */
import type Stripe from "stripe";
import type { KeyObject } from "node:crypto";
import { encodeLicense, LICENSED_MAJOR } from "./license.js";

export interface IssuedLicense {
  license: string;
  name: string;
  email: string;
}

export class ClaimError extends Error {
  constructor(
    message: string,
    readonly status: number,
  ) {
    super(message);
  }
}

/** Minimal slice of the Stripe client this module needs (easy to fake in tests). */
export interface SessionSource {
  checkout: {
    sessions: {
      retrieve(id: string, params: { expand: string[] }): Promise<Stripe.Checkout.Session>;
      list(params: Stripe.Checkout.SessionListParams): Promise<{ data: Stripe.Checkout.Session[] }>;
    };
  };
}

const SESSION_ID = /^cs_(test|live)_[A-Za-z0-9]{10,}$/;

function productIds(session: Stripe.Checkout.Session): string[] {
  return (session.line_items?.data ?? []).map((item) => {
    const product = item.price?.product;
    return typeof product === "string" ? product : (product?.id ?? "");
  });
}

/** The license for `session`, or why there isn't one. */
export function licenseFromSession(
  session: Stripe.Checkout.Session,
  proProductId: string,
  key: KeyObject,
): IssuedLicense {
  if (session.status !== "complete" || session.payment_status !== "paid") {
    throw new ClaimError("This payment hasn't completed yet. Refresh in a moment.", 409);
  }
  if (!productIds(session).includes(proProductId)) {
    throw new ClaimError("This purchase doesn't include PodStudio Pro.", 404);
  }
  const email = session.customer_details?.email ?? "";
  const name = session.customer_details?.name ?? "";
  const license = encodeLicense(
    { v: 1, lid: session.id, name, email, product: "pro", major: LICENSED_MAJOR, iat: session.created },
    key,
  );
  return { license, name, email };
}

export async function claim(
  stripe: SessionSource,
  sessionId: string,
  proProductId: string,
  key: KeyObject,
): Promise<IssuedLicense> {
  if (!SESSION_ID.test(sessionId)) throw new ClaimError("That link is incomplete.", 400);
  let session: Stripe.Checkout.Session;
  try {
    session = await stripe.checkout.sessions.retrieve(sessionId, { expand: ["line_items"] });
  } catch {
    throw new ClaimError("We couldn't find that purchase.", 404);
  }
  return licenseFromSession(session, proProductId, key);
}

/** Every Pro license bought with `email` (for "resend my key"). */
export async function licensesForEmail(
  stripe: SessionSource,
  email: string,
  proProductId: string,
  key: KeyObject,
): Promise<IssuedLicense[]> {
  const { data } = await stripe.checkout.sessions.list({
    customer_details: { email },
    status: "complete",
    limit: 20,
    expand: ["data.line_items"],
  });
  const out: IssuedLicense[] = [];
  for (const session of data) {
    try {
      out.push(licenseFromSession(session, proProductId, key));
    } catch {
      // Not paid or not Pro: skip.
    }
  }
  return out;
}
