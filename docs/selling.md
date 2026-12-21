# Selling PodStudio Pro

## The offer

| | Free | Pro |
| --- | :---: | :---: |
| Linux: battery, noise control, ear detection, every device setting | ✓ | ✓ |
| Windows: battery, open-lid pop-up, ear detection, volume and mic | ✓ | ✓ |
| Windows: noise control and device settings (PodStudio driver) | | ✓ |
| Equalizer | | ✓ |
| Head tracking and OpenTrack output | | ✓ |
| Conversation boost (custom transparency) | | ✓ |

- **One-time purchase**, launch price **€14.99**. Stripe converts it to local currencies.
- A license covers **every PodStudio 2.x release**. A future PodStudio 3 can be a paid upgrade.
- **30-day Pro trial** from first launch, with no card or account. When it ends the app
  keeps working as Free and the Pro rows show a Pro tag.

## How a sale works

1. The **Buy PodStudio Pro** button opens `https://<issuer>/buy`.
2. That route redirects to the Stripe Payment Link from `STRIPE_PAYMENT_LINK`.
3. Stripe Managed Payments takes the payment. Stripe is the merchant of record, so it
   calculates, collects and files VAT and sales tax.
4. Stripe redirects to `/thanks?session_id=…`. The issuer checks that the session is paid
   and includes PodStudio Pro, then signs a license.
5. **Open in PodStudio** activates the license in the running app through
   `podstudio://activate?key=…`. The buyer can also copy the key and paste it in
   Settings → PodStudio Pro.

Stripe is the only record of sales. Licenses are deterministic: the same checkout
always produces the same key. That makes the thanks page safe to reload, and lets
`/api/recover` re-send keys by email.

## Licenses

A license looks like `PS2-<payload>.<signature>`:

- `payload` is base64url JSON: `{v, lid, name, email, product, major, iat}`.
- `signature` is an Ed25519 signature of those bytes.

The app checks the signature offline against the public key in
`crates/podstudio-core/src/entitlements.rs`. It never contacts a server, and it shows
"Licensed to {name}".

### The signing key

| | |
| --- | --- |
| Private key (seed) | `~/.config/podstudio-signing/license-signing.key`, mode 600. **Back it up** to a password manager. Never commit it. |
| Issuer secret | The same value, in Vercel as `LICENSE_SIGNING_KEY` (Sensitive). |
| Public key | Compiled into the app (`LICENSE_PUBLIC_KEY`). `podstudio-license pubkey` prints it. |

If the private key leaks, anyone can mint licenses. To rotate it:

1. Run `podstudio-license keygen` (move the old file away first).
2. Embed the new public key.
3. Accept both keys for a release cycle so existing buyers keep working.
4. Update `LICENSE_SIGNING_KEY` in Vercel.

### Support

```sh
# Issue a key by hand (refund replacement, press, giveaways)
cargo run -p podstudio-license-tool -- issue --name "Ada Lovelace" --email ada@example.com

# Check a key a customer sends you
cargo run -p podstudio-license-tool -- verify PS2-…
```

For a lost key, send the buyer to the issuer's home page: it emails every key bought
with their address, once email is configured. Without email, find the payment in the
Stripe Dashboard and open `https://<issuer>/thanks?session_id=<cs_…>`.

Refunds go through the Stripe Dashboard. Offline licenses can't be revoked, which is
normal at this price; revocation would need the app to phone home.

### What it protects

Signed licenses stop anyone from generating keys. They don't stop someone from editing
the open-source code to skip the check, and no offline scheme can. The parts worth paying
for are the signed Windows driver, the convenience and updates. Price for honest buyers.

## Setting up Stripe

The Stripe MCP server can do the setup: `claude mcp add --transport http stripe https://mcp.stripe.com`, then `/mcp` to sign in.

1. In the Dashboard, turn on **Managed Payments** (Settings → Payments). Stripe reviews
   the account first.
2. Create the **PodStudio Pro** product, with tax code *Downloadable software, personal
   use*, and a one-time price of €14.99.
3. Create a **Payment Link** for that price:
   - Managed Payments on.
   - After payment: redirect to `https://<issuer>/thanks?session_id={CHECKOUT_SESSION_ID}`.
   - Collect the customer's name (it appears in the license).
4. In Vercel, set `STRIPE_PRO_PRODUCT_ID` (`prod_…`) and `STRIPE_PAYMENT_LINK`
   (`https://buy.stripe.com/…`). Set `STRIPE_SECRET_KEY` to a restricted key with
   *Checkout Sessions: Read*.
5. *(Optional, for emailed keys.)*
   - Add a webhook for `checkout.session.completed` to `https://<issuer>/api/webhook`,
     and set `STRIPE_WEBHOOK_SECRET`.
   - Set `RESEND_API_KEY` and `LICENSE_EMAIL_FROM`, using a verified domain.

Test the whole flow in Stripe test mode first. Card `4242 4242 4242 4242` should go from
Buy to the thanks page, then Open in PodStudio, and end with "Licensed to …".

The app opens `BUY_PRO_URL` (`apps/desktop/src-tauri/src/lib.rs`) and the browser demo uses
`apps/desktop/src/lib/store.ts`. Both point at `https://podstudio-license.vercel.app`. If the
issuer gets another domain, change both.
