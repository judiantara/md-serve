function toggleSidebar() {
  const sidebar = document.querySelector('.sidebar');
  const mainContent = document.querySelector('.main-content');
  const btn = document.querySelector('.toggle-btn');

  sidebar.classList.toggle('collapsed');
  mainContent.classList.toggle('expanded');
  btn.classList.toggle('collapsed');

  if (sidebar.classList.contains('collapsed')) {
    btn.innerHTML = "&rarr;";
  } else {
    btn.innerHTML = "&larr;";
  }
}

document.addEventListener("DOMContentLoaded", function() {
  mermaid.initialize({ startOnLoad: true });
});
