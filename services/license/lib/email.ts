/**
 * Optional license emails through Resend. Without RESEND_API_KEY and
 * LICENSE_EMAIL_FROM nothing is sent, and buyers get their key on the
 * thanks page only.
 */
import type { IssuedLicense } from "./issue.js";

export function emailEnabled(): boolean {
  return Boolean(process.env.RESEND_API_KEY && process.env.LICENSE_EMAIL_FROM);
}

const escape = (s: string) =>
  s.replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" })[c]!);

export function licenseEmail(licenses: IssuedLicense[]) {
  const greeting = licenses[0]?.name ? `Hi ${licenses[0].name},` : "Hi,";
  const keys = licenses.map((l) => l.license);
  const text = [
    greeting,
    "",
    "Thanks for getting PodStudio Pro. Your license key:",
    "",
    ...keys,
    "",
    "Open PodStudio → Settings → PodStudio Pro → Enter license key, and paste it.",
    "It works for every PodStudio 2.x release.",
  ].join("\n");
  const html = `<div style="font:15px/1.5 -apple-system,Segoe UI,Inter,sans-serif;color:#19191b;max-width:520px">
<p>${escape(greeting)}</p>
<p>Thanks for getting PodStudio Pro. Your license key:</p>
${keys
  .map(
    (k) =>
      `<p style="font:12px/1.5 ui-monospace,Menlo,Consolas,monospace;word-break:break-all;background:#f5f5f6;border-radius:8px;padding:12px">${escape(k)}</p>
<p><a href="podstudio://activate?key=${encodeURIComponent(k)}" style="color:#2370e8">Open in PodStudio</a></p>`,
  )
  .join("")}
<p style="color:#6b6b70">Or open PodStudio → Settings → PodStudio Pro → Enter license key, and paste it. It works for every PodStudio 2.x release.</p>
</div>`;
  return { subject: "Your PodStudio Pro license", text, html };
}

export async function sendLicenseEmail(to: string, licenses: IssuedLicense[]): Promise<void> {
  if (!emailEnabled() || licenses.length === 0) return;
  const { subject, text, html } = licenseEmail(licenses);
  const res = await fetch("https://api.resend.com/emails", {
    method: "POST",
    headers: { Authorization: `Bearer ${process.env.RESEND_API_KEY}`, "Content-Type": "application/json" },
    body: JSON.stringify({ from: process.env.LICENSE_EMAIL_FROM, to, subject, text, html }),
  });
  if (!res.ok) throw new Error(`Resend ${res.status}: ${await res.text()}`);
}
