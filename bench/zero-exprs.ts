// Turns Zero's own compact expressions into the JSON that its prover reads, with Zero's own parser.
// usage: node zero-exprs.ts ZERO_HOME < {"params": [...], "folds": [...], "exprs": [...]}
import { readFileSync } from "node:fs";
const { parseCompactExpr, specExprToCanonicalJson } = await import(process.argv[2] + "/src/experimental/prove/compact-expr.ts");
const j = JSON.parse(readFileSync(0, "utf8"));
const scope = { params: new Set(j.params), lets: new Set(), folds: new Set(j.folds), vars: new Set() };
console.log(JSON.stringify(j.exprs.map((t: string) => {
  const r = parseCompactExpr(t, scope);
  return r.ok ? { ok: true, json: JSON.parse(specExprToCanonicalJson(r.expr)) } : r;
})));
