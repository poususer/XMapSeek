export interface MenuAnchor {
  x: number;
  y: number;
  width: number;
  height: number;
  viewportWidth: number;
  viewportHeight: number;
  pad?: number;
}

export interface MenuCoords {
  left: number;
  top: number;
  maxHeight: number;
}

/** 计算右键菜单贴边坐标：靠近底边/右边时自动向上/向左翻折，绝不被视口裁切 */
export function computeMenuPosition({
  x,
  y,
  width,
  height,
  viewportWidth,
  viewportHeight,
  pad = 8,
}: MenuAnchor): MenuCoords {
  const maxHeight = Math.max(80, viewportHeight - pad * 2);
  const maxWidth = Math.max(80, viewportWidth - pad * 2);
  const effectiveW = Math.min(width, maxWidth);
  const effectiveH = Math.min(height, maxHeight);

  let left = x;
  if (x + effectiveW + pad > viewportWidth) {
    left = x - effectiveW >= pad ? x - effectiveW : viewportWidth - effectiveW - pad;
  }
  left = Math.max(pad, Math.min(left, viewportWidth - effectiveW - pad));

  let top = y;
  if (y + effectiveH + pad > viewportHeight) {
    top = y - effectiveH >= pad ? y - effectiveH : viewportHeight - effectiveH - pad;
  }
  top = Math.max(pad, Math.min(top, viewportHeight - effectiveH - pad));

  return { left, top, maxHeight };
}
