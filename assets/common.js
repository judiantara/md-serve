// Sidebar collapse state, remembered across pages (per browser).
// This file is loaded in <head>, so the class is set on <html> before the first paint:
// navigating with a collapsed sidebar doesn't flash it open again.
var SIDEBAR_KEY = "md-serve.sidebar-collapsed";

function loadCollapsed() {
  try {
    var saved = localStorage.getItem(SIDEBAR_KEY);
    if (saved !== null) return saved === "1";
  } catch (e) { /* storage blocked: fall through to the default */ }
  return window.matchMedia("(max-width: 800px)").matches; // small screens start collapsed
}

function saveCollapsed(collapsed) {
  try { localStorage.setItem(SIDEBAR_KEY, collapsed ? "1" : "0"); } catch (e) {}
}

function updateToggleButton() {
  var btn = document.querySelector(".toggle-btn");
  if (!btn) return;
  var collapsed = document.documentElement.classList.contains("sidebar-collapsed");
  btn.innerHTML = collapsed ? "&rarr;" : "&larr;";
  btn.title = collapsed ? "Show sidebar" : "Hide sidebar";
  btn.setAttribute("aria-expanded", String(!collapsed));
}

function toggleSidebar() {
  var collapsed = document.documentElement.classList.toggle("sidebar-collapsed");
  saveCollapsed(collapsed);
  updateToggleButton();
}

document.documentElement.classList.toggle("sidebar-collapsed", loadCollapsed());

// Folders closed in the file tree, remembered across pages by folder id.
var TREE_KEY = "md-serve.closed-folders";

function loadClosedFolders() {
  try { return JSON.parse(localStorage.getItem(TREE_KEY)) || []; } catch (e) { return []; }
}

function saveClosedFolders() {
  var closed = [];
  document.querySelectorAll(".nav-tree details").forEach(function(d) {
    if (!d.open) closed.push(d.dataset.id);
  });
  try { localStorage.setItem(TREE_KEY, JSON.stringify(closed)); } catch (e) {}
}

// Called by an inline script right after the sidebar markup, before the rest of the
// page renders. Folders on the path to the current page (data-current) stay open.
function restoreTree() {
  var closed = loadClosedFolders();
  document.querySelectorAll(".nav-tree details").forEach(function(d) {
    if (closed.indexOf(d.dataset.id) !== -1 && !d.hasAttribute("data-current")) d.open = false;
    d.addEventListener("toggle", saveClosedFolders);
  });
  var active = document.querySelector(".nav-tree a.active");
  if (active) active.scrollIntoView({ block: "nearest" });
}

document.addEventListener("DOMContentLoaded", function() {
  updateToggleButton();
  mermaid.initialize({ startOnLoad: true });
  // Enable the slide animation only after the initial layout is in place.
  requestAnimationFrame(function() {
    document.documentElement.classList.add("sidebar-animate");
  });
});
