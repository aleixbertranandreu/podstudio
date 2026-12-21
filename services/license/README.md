# PodStudio license issuer

Turns a paid Stripe checkout into a signed PodStudio Pro license. It has no
database: Stripe is the record of every sale, and the same checkout always
produces the same license, so a buyer can reload the page or ask again
without anything being duplicated.

```
Buy Pro (app) ──▶ Stripe Payment Link ──▶ /thanks?session_id=cs_…
                                            │  GET /api/claim
                                            ▼
                          checks the session is paid and is PodStudio Pro,
                          signs PS2-<payload>.<signature> (Ed25519)
                                            │
                     "Open in PodStudio" ── podstudio://activate?key=…
```

| Route | What it does |
| --- | --- |
| `GET /api/claim?session_id=` | Returns `{ license, name, email }` for a paid Pro checkout. `409` while payment settles (the page retries). |
| `POST /api/webhook` | `checkout.session.completed`: emails the key. Only if email is configured. |
| `POST /api/recover` `{ email }` | Re-sends every key bought with that email. Same answer whether or not it exists. |
| `GET /buy` | Redirects to the current Payment Link (`STRIPE_PAYMENT_LINK`). The app's Buy Pro button opens this, so prices and links can change without an app release. |
| `/thanks` | Success page: key, Copy, Open in PodStudio. |
| `/` | "Lost your license key?" form. |

## Environment

| Variable | Required | Value |
| --- | --- | --- |
| `LICENSE_SIGNING_KEY` | yes | Contents of `~/.config/podstudio-signing/license-signing.key`. Mark it **Sensitive**. |
| `STRIPE_SECRET_KEY` | yes | A **restricted** key with *Checkout Sessions: Read* only. |
| `STRIPE_PRO_PRODUCT_ID` | yes | `prod_…` of PodStudio Pro. |
| `STRIPE_PAYMENT_LINK` | yes | `https://buy.stripe.com/…`, the Pro Payment Link. |
| `STRIPE_WEBHOOK_SECRET` | for email | `whsec_…` of the webhook endpoint. |
| `RESEND_API_KEY`, `LICENSE_EMAIL_FROM` | for email | e.g. `PodStudio <licenses@yourdomain>` on a verified domain. |

Without the email variables everything still works; buyers get their key on
the thanks page, and Stripe's receipt links back to it.

## Develop

```sh
npm install
npm test          # signing, Stripe checks, Rust ↔ TypeScript compatibility
npm run typecheck
```

## Deploy

```sh
vercel link       # once, from services/license
vercel env add LICENSE_SIGNING_KEY production --sensitive < ~/.config/podstudio-signing/license-signing.key
vercel env add STRIPE_SECRET_KEY production --sensitive
vercel env add STRIPE_PRO_PRODUCT_ID production
vercel env add STRIPE_PAYMENT_LINK production
vercel deploy --prod
```

Then point the Payment Link's confirmation page at
`https://<domain>/thanks?session_id={CHECKOUT_SESSION_ID}`.

The signing key must match the public key compiled into
`crates/podstudio-core/src/entitlements.rs`; `npm test` and `cargo test`
both check their halves. See `docs/selling.md` for rotating it.
