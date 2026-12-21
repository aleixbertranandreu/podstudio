import type Stripe from "stripe";
import { licenseFromSession } from "../lib/issue.js";
import { emailEnabled, sendLicenseEmail } from "../lib/email.js";
import { json, services } from "../lib/env.js";

/**
 * POST /api/webhook — Stripe `checkout.session.completed`.
 * Emails the license when email delivery is configured; the thanks page
 * works without it.
 */
export async function POST(request: Request) {
  const secret = process.env.STRIPE_WEBHOOK_SECRET;
  if (!secret) return json({ error: "webhook not configured" }, 501);

  const { stripe, key, proProductId } = services();
  let event: Stripe.Event;
  try {
    event = await stripe.webhooks.constructEventAsync(
      await request.text(),
      request.headers.get("stripe-signature") ?? "",
      secret,
    );
  } catch {
    return json({ error: "invalid signature" }, 400);
  }

  if (event.type !== "checkout.session.completed" || !emailEnabled()) {
    return json({ received: true });
  }

  const session = await stripe.checkout.sessions.retrieve(event.data.object.id, { expand: ["line_items"] });
  try {
    const issued = licenseFromSession(session, proProductId, key);
    if (issued.email) await sendLicenseEmail(issued.email, [issued]);
  } catch (e) {
    // Not a paid Pro purchase (e.g. async payment still pending): nothing to send yet.
    console.info("webhook: no license sent", session.id, (e as Error).message);
  }
  return json({ received: true });
}
