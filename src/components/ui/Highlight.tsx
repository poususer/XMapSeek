import { Fragment } from 'react';
import { splitByRanges } from '../../utils/text';

export function Highlight({ text, ranges }: { text: string; ranges: readonly [number, number][] }) {
  if (ranges.length === 0) return <>{text}</>;
  return (
    <>
      {splitByRanges(text, ranges).map((seg, i) =>
        seg.hit ? (
          <mark key={i} className="hl">
            {seg.text}
          </mark>
        ) : (
          <Fragment key={i}>{seg.text}</Fragment>
        ),
      )}
    </>
  );
}
