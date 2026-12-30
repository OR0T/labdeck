import { useState } from "react";

/** Rows drawn at first, and with each stretch scrolled to: thousands of rows drawn at once take the
 *  browser hundreds of megabytes and a second or more. */
const ROWS = 300;
const NEAR_PX = 1500;

export function CsvTable({ rows }: { rows: string[][] }) {
  const [shown, setShown] = useState(ROWS);
  const [head, ...body] = rows;
  return (
    <div
      className="fileview-csv"
      onScroll={({ currentTarget: at }) => {
        if (shown < body.length && at.scrollHeight - at.scrollTop - at.clientHeight < NEAR_PX) setShown(shown + ROWS);
      }}
    >
      <table className="csv-table num">
        {head && (
          <thead>
            <tr>
              <th className="csv-rn">#</th>
              {head.map((cell, ci) => (
                <th key={ci}>{cell}</th>
              ))}
            </tr>
          </thead>
        )}
        <tbody>
          {body.slice(0, shown).map((r, ri) => (
            <tr key={ri}>
              <td className="csv-rn">{ri + 1}</td>
              {r.map((cell, ci) => (
                <td key={ci}>{cell}</td>
              ))}
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}
