/**
 * GET /buy → the current Stripe Payment Link. The app links here rather than
 * to Stripe, so price or link changes never need an app release.
 */
export function GET() {
  const link = process.env.STRIPE_PAYMENT_LINK;
  if (!link?.startsWith("https://")) {
    return Response.json({ error: "Checkout isn't available right now." }, { status: 503 });
  }
  return new Response(null, { status: 302, headers: { Location: link, "Cache-Control": "no-store" } });
}
