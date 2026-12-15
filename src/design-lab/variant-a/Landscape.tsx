import { memo, useEffect, useRef } from 'react';
import { motion, useReducedMotion } from 'motion/react';

function paint(canvas: HTMLCanvasElement) {
  const context = canvas.getContext('2d', { willReadFrequently: true });
  if (!context) return;
  const width = canvas.width;
  const height = canvas.height;
  let seed = 724;
  function random() {
    seed = (Math.imul(seed, 1664525) + 1013904223) >>> 0;
    return seed / 4294967296;
  }

  function pine(left: number, top: number, size: number) {
    context!.beginPath();
    context!.moveTo(left, top + 6);
    context!.lineTo(left - 0.7, top - size);
    for (let tier = 0; tier < 18; tier++) {
      const span = size * (tier + 3) * (random() + 0.65) / 85;
      const base = top - size + size * tier / 24;
      const end = left + span * (tier % 2 ? 1 : -1);
      context!.moveTo(left, base);
      context!.lineTo(end, base + span * 0.35);
      for (let needle = 0; needle < 9; needle++) {
        context!.lineTo(end + (random() - 0.5) * span, base + random() * size * 0.12);
      }
    }
    context!.stroke();
  }

  function ridge(points: number[], color: string, roughness: number, trees = false) {
    const step = width / (points.length - 1);
    const line: number[] = [];
    function fracture(from: number, to: number, start: number, end: number, scale: number) {
      if (to - from <= 1) {
        line[from] = start;
        return;
      }
      const mid = Math.floor((from + to) / 2);
      const value = (start + end) / 2 + (random() - 0.5) * scale;
      fracture(from, mid, start, value, scale * 0.67);
      fracture(mid, to, value, end, scale * 0.67);
    }
    points.slice(1).forEach((value, index) =>
      fracture(Math.round(index * step), Math.round((index + 1) * step), points[index]!, value, roughness));
    const wash = context!.createLinearGradient(0, Math.min(...points), 0, Math.min(...points) + 280);
    wash.addColorStop(0, color);
    wash.addColorStop(1, '#f5f3ec');
    context!.fillStyle = wash;
    context!.beginPath();
    context!.moveTo(0, height);
    line.forEach((value, index) => context!.lineTo(index, value));
    context!.lineTo(width, height);
    context!.fill();
    context!.strokeStyle = color;
    context!.lineWidth = 1.3;
    line.forEach((value, index) => {
      context!.globalAlpha = random() * 0.18;
      context!.beginPath();
      context!.moveTo(index, value);
      context!.quadraticCurveTo(index - 10, value + 37, index - 47, value + random() * 140);
      context!.stroke();
      if (trees && random() < 0.13) {
        context!.globalAlpha = random() * 0.65 + 0.35;
        pine(index, value, 4 + random() ** 3 * 45);
      }
    });
    context!.globalAlpha = 1;
  }

  context.clearRect(0, 0, width, height);
  ridge([235, 167, 273, 251, 168, 213, 145, 217, 267, 256, 212, 248, 179, 240, 180, 138, 207], '#d6dcd4', 70);
  ridge([280, 240, 292, 201, 225, 289, 236, 295, 279, 303, 271, 231, 314, 211, 284, 226, 160], '#b9c7c0', 100);
  ridge([228, 313, 356, 325, 244, 330, 375, 388, 412, 370, 339, 297, 332, 370, 294, 271, 327], '#8fa59f', 98);
  ridge([370, 395, 442, 376, 402, 520, 600, 520, 493, 451, 412, 342, 395, 311, 237], '#728e88', 86, true);
  ridge([295, 375, 512, 468, 524, 564, 638, 541, 577, 590, 547, 480, 396, 425, 354], '#435e5a', 70, true);

  const pixels = context.getImageData(0, 0, width, height);
  for (let offset = 0; offset < pixels.data.length; offset += 4) {
    const noise = (random() - 0.5) * 24;
    for (let channel = 0; channel < 3; channel++) {
      pixels.data[offset + channel] = pixels.data[offset + channel]! + noise;
    }
  }
  context.putImageData(pixels, 0, 0);
}

export const Landscape = memo(function Landscape({ expanded }: { expanded: boolean }) {
  const canvas = useRef<HTMLCanvasElement>(null);
  const reduced = useReducedMotion();
  useEffect(() => {
    const frame = requestAnimationFrame(() => {
      if (canvas.current) paint(canvas.current);
    });
    return () => cancelAnimationFrame(frame);
  }, []);
  return <div className="landscape" aria-hidden>
    <motion.div className="horizon" animate={{ y: expanded ? '22%' : 0 }} transition={{ type: 'spring', stiffness: 64, damping: 17 }}>
      <div className="sun" />
      <canvas width="2560" height="790" ref={canvas} />
      <svg className="flock" viewBox="0 0 230 100" fill="currentColor">
        {[[4, 51, 1], [54, 20, 0.78], [91, 60, 0.52], [123, 35, 0.63], [169, 15, 0.42]].map(([left, top, size], index) =>
          <g transform={`translate(${left} ${top}) scale(${size})`} key={left}>
            <motion.path animate={reduced ? {} : { scaleY: [1, 0.25, 1] }}
              transition={{ duration: 3 + index / 3, delay: index * 0.39, repeat: Infinity, ease: 'easeInOut' }}
              d="M0 0 Q13 0 21 10 Q30 1 45 6 Q31 5 21 14 Q12 4 0 0" />
          </g>)}
      </svg>
    </motion.div>
  </div>;
});
