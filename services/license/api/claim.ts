import { claim, ClaimError } from "../lib/issue.js";
import { json, services } from "../lib/env.js";

/** GET /api/claim?session_id=cs_… → { license, name, email } for a paid Pro checkout. */
export async function GET(request: Request) {
  const sessionId = new URL(request.url).searchParams.get("session_id") ?? "";
  try {
    const { stripe, key, proProductId } = services();
    return json(await claim(stripe, sessionId, proProductId, key));
  } catch (e) {
    if (e instanceof ClaimError) return json({ error: e.message }, e.status);
    console.error("claim failed", e);
    return json({ error: "Something went wrong. Your purchase is safe; try again in a minute." }, 500);
  }
}
