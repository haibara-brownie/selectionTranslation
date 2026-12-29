import drawing from "../../data/tray-small.svg?raw";
import smallMark from "../../data/tray-small.svg?inline";
import appMark from "../../src-tauri/icons/128x128.png?inline";

/** Render as images to isolate the artwork from the toolbar's global stroke rules. */
export function brandImage(size: number): HTMLImageElement {
  const img = new Image(size, size);
  img.src = size <= 32 ? smallMark : appMark;
  img.alt = "";
  img.draggable = false;
  img.className = "brand-art";
  return img;
}

// Single stroke grid for the two WebViews. Paths are local constants only.
const paths: Record<string, string> = {
  pin: "M9 4h6m-5 0-1 7-3 3v1h12v-1l-3-3-1-7m-2 11v6",
  settings: "M9 4 10 2h4l1 2 2 1 2 .2 2 3-1 2v3l1 2-2 3-2 .2-2 1-1 2h-4l-1-2-2-1-2-.2-2-3 1-2v-3l-1-2 2-3L7 5Z M15.5 12a3.5 3.5 0 1 1-7 0 3.5 3.5 0 0 1 7 0",
  close: "m6 6 12 12M18 6 6 18",
  clipboard: "M9 5H6a1 1 0 0 0-1 1v14a1 1 0 0 0 1 1h12a1 1 0 0 0 1-1V6a1 1 0 0 0-1-1h-3M9 3h6v4H9zM9 12h6M9 16h4",
  copy: "M10 9h9q2 0 2 2v8q0 2-2 2h-9q-2 0-2-2v-8q0-2 2-2ZM15 5V4q0-1-2-1H5Q3 3 3 5v9q0 1 2 1",
  language: "M3 6h12M9 3v3m3 0q-1 8-9 11m2-8q2 4 6 6m1 6 5-12 5 12m-8-4h6",
  arrow: "M4 12h16m-6-6 6 6-6 6",
  general: "M3 7h3m5 0h10M3 17h10m5 0h3M6 7a2.5 2.5 0 1 0 5 0 2.5 2.5 0 1 0-5 0M13 17a2.5 2.5 0 1 0 5 0 2.5 2.5 0 1 0-5 0",
  providers: "m12 3 9 5-9 5-9-5 9-5Zm-9 9 9 5 9-5M3 16l9 5 9-5",
  prompts: "M5 4h14q2 0 2 2v10q0 2-2 2H9l-6 3V6q0-2 2-2Zm2 5h10M7 13h6",
  about: "M21 12a9 9 0 1 1-18 0 9 9 0 1 1 18 0M12 11v5M12 8h.01",
};
export function icons() {
  // Keep each card on its own transparent image. Reuse the original paths
  // and transforms so the resting mark is identical to the tray artwork.
  const host = document.querySelector(".brand");
  const root = new DOMParser().parseFromString(drawing, "image/svg+xml").documentElement;
  const groups = root.querySelectorAll("g");
  if (groups.length === 2) {
    const cards = Array.from(groups, (group, index) => {
      const card = root.cloneNode(false) as Element;
      card.append(group);
      const image = brandImage(26);
      image.src = "data:image/svg+xml," + encodeURIComponent(new XMLSerializer().serializeToString(card));
      image.classList.add(index ? "front-card" : "back-card");
      return image;
    });
    const base = brandImage(26);
    base.src = "data:image/svg+xml," + encodeURIComponent(new XMLSerializer().serializeToString(root));
    host?.replaceChildren(base, ...cards);
  } else host?.replaceChildren(brandImage(26));
  const favicon = document.createElement("link");
  favicon.rel = "icon";
  favicon.href = smallMark;
  document.head.append(favicon);
  for (const item of document.querySelectorAll<HTMLElement>("[data-icon]")) {
    const svg = document.createElementNS("http://www.w3.org/2000/svg", "svg");
    const path = document.createElementNS(svg.namespaceURI, "path");
    path.setAttribute("d", paths[item.dataset.icon!]!);
    svg.setAttribute("viewBox", "0 0 24 24");
    svg.setAttribute("aria-hidden", "true");
    svg.append(path);
    item.prepend(svg);
    if (item.title && !item.textContent) item.setAttribute("aria-label", item.title);
  }
}

/** Rust emits color-scheme from the selected flavor, which can override the OS. */
export function applyTheme(style: HTMLStyleElement, css: string) {
  style.textContent = css;
  document.documentElement.toggleAttribute("data-dark", /color-scheme:\s*dark/.test(css));
}
