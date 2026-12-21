const form = document.getElementById("form");
const status = document.getElementById("status");
form.addEventListener("submit", async (e) => {
  e.preventDefault();
  status.classList.remove("error");
  status.textContent = "Sending…";
  try {
    const res = await fetch("/api/recover", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ email: document.getElementById("email").value }),
    });
    const body = await res.json();
    if (!res.ok) throw new Error(body.error);
    status.textContent = body.message;
  } catch (err) {
    status.classList.add("error");
    status.textContent = err.message || "Something went wrong. Try again.";
  }
});
