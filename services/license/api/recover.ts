import { licensesForEmail } from "../lib/issue.js";
import { emailEnabled, sendLicenseEmail } from "../lib/email.js";
import { json, services } from "../lib/env.js";

const EMAIL = /^[^\s@]+@[^\s@]+\.[^\s@]+$/;

/**
 * POST /api/recover { email } — re-sends every Pro license bought with that email.
 * Always answers the same way, so it can't be used to discover who bought.
 */
export async function POST(request: Request) {
  if (!emailEnabled()) return json({ error: "Key recovery by email isn't available yet. Write to support." }, 501);
  const { email } = (await request.json().catch(() => ({}))) as { email?: string };
  if (!email || !EMAIL.test(email)) return json({ error: "Enter the email you used to buy." }, 400);

  const { stripe, key, proProductId } = services();
  try {
    const licenses = await licensesForEmail(stripe, email.trim(), proProductId, key);
    await sendLicenseEmail(email.trim(), licenses);
  } catch (e) {
    console.error("recover failed", e);
  }
  return json({ ok: true, message: "If there's a purchase with that email, its key is on its way." });
}
