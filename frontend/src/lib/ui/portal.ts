/**
 * Moves an element to the end of <body>. For full-screen overlays inside a page: the page area is a
 * stacking context (it has a view-transition-name), which would keep them under the top and tab bars.
 */
export function portal(node: HTMLElement) {
	document.body.appendChild(node);
	return {
		destroy() {
			node.remove();
		}
	};
}
