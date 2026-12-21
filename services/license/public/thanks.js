const $ = (id) => document.getElementById(id);
const show = (id) => {
  for (const s of ["loading", "done", "failed"]) $(s).classList.toggle("hidden", s !== id);
};
const sessionId = new URLSearchParams(location.search).get("session_id") ?? "";

async function load(attempt = 0) {
  try {
    const res = await fetch(`/api/claim?session_id=${encodeURIComponent(sessionId)}`);
    const body = await res.json();
    // Payment can lag the redirect by a moment: retry while it settles.
    if (res.status === 409 && attempt < 6) return setTimeout(() => load(attempt + 1), 1500);
    if (!res.ok) throw new Error(body.error || "Something went wrong.");
    $("key").textContent = body.license;
    $("open").href = `podstudio://activate?key=${encodeURIComponent(body.license)}`;
    if (body.name) $("title").textContent = `Thanks, ${body.name.split(" ")[0]}`;
    $("copy").onclick = async () => {
      await navigator.clipboard.writeText(body.license);
      $("copy").textContent = "Copied";
      setTimeout(() => ($("copy").textContent = "Copy key"), 1600);
    };
    show("done");
  } catch (e) {
    $("reason").textContent = e.message;
    show("failed");
  }
}
load();
