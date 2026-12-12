// Enregistrement du service worker (installation en PWA sur tablette).
if ("serviceWorker" in navigator) {
  navigator.serviceWorker.register("/sw.js").catch(() => {});
}

// Demande de confirmation sur les boutons marqués data-confirmer.
document.addEventListener("submit", (e) => {
  const message = e.submitter && e.submitter.dataset.confirmer;
  if (message && !window.confirm(message)) {
    e.preventDefault();
  }
});

// Formulaire utilisateur : n'afficher que le champ de périmètre utile au rôle.
function majPerimetre() {
  const role = document.getElementById("role");
  if (!role) return;
  document.querySelectorAll("[data-pour-role]").forEach((el) => {
    el.hidden = el.dataset.pourRole !== role.value;
  });
}
document.addEventListener("change", (e) => {
  if (e.target.id === "role") majPerimetre();
});
document.addEventListener("DOMContentLoaded", majPerimetre);
