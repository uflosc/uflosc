// SPDX-License-Identifier: AGPL-3.0-or-later
// xterm.js writes its styles into elements of the page, which the policy of uflosc forbids (style-src 'self'). vite.config.ts puts this in
// their place: what is written into it goes to a sheet of the document, which the policy allows because only our own scripts can do that.
export function sheet(): HTMLElement {
  const css = new CSSStyleSheet();
  document.adoptedStyleSheets = [...document.adoptedStyleSheets, css];
  const element = document.createElement("template");
  Object.defineProperty(element, "textContent", { set: (text: string) => css.replaceSync(text) });
  element.remove = () => {
    document.adoptedStyleSheets = document.adoptedStyleSheets.filter((one) => one !== css);
    Element.prototype.remove.call(element);
  };
  return element;
}
