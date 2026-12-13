// tree.go ported almost line by line. JS objects are references, like Go
// pointers, so the parent/child rewiring of the original carries over as is.

import type { Handler } from "./types.ts";
import type { RouteContext } from "./context.ts";

// ---------------------------------------------------------------- methods
// Bitset of HTTP methods. JS bitwise operators work on 32-bit integers,
// which leaves room for 31 flags.
export const mSTUB = 1 << 0;
export const mCONNECT = 1 << 1;
export const mDELETE = 1 << 2;
export const mGET = 1 << 3;
export const mHEAD = 1 << 4;
export const mOPTIONS = 1 << 5;
export const mPATCH = 1 << 6;
export const mPOST = 1 << 7;
export const mPUT = 1 << 8;
export const mQUERY = 1 << 9;
export const mTRACE = 1 << 10;
export let mALL = mCONNECT | mDELETE | mGET | mHEAD | mOPTIONS | mPATCH | mPOST | mPUT | mQUERY | mTRACE;

// Map keeps insertion order (unlike Go maps), so iteration is deterministic.
export const methodMap = new Map<string, number>([
  ["CONNECT", mCONNECT], ["DELETE", mDELETE], ["GET", mGET], ["HEAD", mHEAD],
  ["OPTIONS", mOPTIONS], ["PATCH", mPATCH], ["POST", mPOST], ["PUT", mPUT],
  ["QUERY", mQUERY], ["TRACE", mTRACE],
]);
export const reverseMethodMap = new Map<number, string>([...methodMap].map(([k, v]) => [v, k]));

export function registerMethod(method: string): void {
  if (!method) return;
  method = method.toUpperCase();
  if (methodMap.has(method)) return;
  const n = methodMap.size;
  if (n + 2 > 31) throw new Error(`chi: max number of methods reached (31)`);
  const mt = 2 << n;
  methodMap.set(method, mt);
  reverseMethodMap.set(mt, method);
  mALL |= mt;
}

// ------------------------------------------------------------------ nodes
export const ntStatic = 0; // /home
export const ntRegexp = 1; // /{id:[0-9]+}
export const ntParam = 2; // /{user}
export const ntCatchAll = 3; // /api/v1/*

export interface Endpoint {
  handler: Handler | null;
  pattern: string;
  paramKeys: string[];
}

export class Node {
  typ = ntStatic;
  label = 0; // char code of the first prefix character
  tail = 0; // char code that ends a param segment, default '/'
  prefix = "";
  rex: RegExp | null = null;
  endpoints: Map<number, Endpoint> | null = null;
  subroutes: unknown = null;
  children: Node[][] = [[], [], [], []];

  constructor(init?: Partial<Node>) {
    Object.assign(this, init);
  }

  isLeaf(): boolean {
    return this.endpoints !== null;
  }

  insertRoute(method: number, pattern: string, handler: Handler): Node {
    let n: Node = this;
    let parent: Node;
    let search = pattern;

    for (;;) {
      if (search.length === 0) {
        n.setEndpoint(method, handler, pattern);
        return n;
      }

      const label = search.charCodeAt(0);
      let segTail = 0, segEndIdx = 0, segTyp = ntStatic, segRexpat = "";
      if (label === LBRACE || label === STAR) {
        ({ typ: segTyp, rexpat: segRexpat, tail: segTail, end: segEndIdx } = patNextSegment(search));
      }
      const prefix = segTyp === ntRegexp ? segRexpat : "";

      parent = n;
      const edge = n.getEdge(segTyp, label, segTail, prefix);

      if (edge === null) {
        const child = new Node({ label, tail: segTail, prefix: search });
        const hn = parent.addChild(child, search);
        hn.setEndpoint(method, handler, pattern);
        return hn;
      }
      n = edge;

      if (n.typ > ntStatic) {
        search = search.slice(segEndIdx);
        continue;
      }

      const common = longestPrefix(search, n.prefix);
      if (common === n.prefix.length) {
        search = search.slice(common);
        continue;
      }

      // Split the node.
      const child = new Node({ typ: ntStatic, prefix: search.slice(0, common) });
      parent.replaceChild(search.charCodeAt(0), segTail, child);

      n.label = n.prefix.charCodeAt(common);
      n.prefix = n.prefix.slice(common);
      child.addChild(n, n.prefix);

      search = search.slice(common);
      if (search.length === 0) {
        child.setEndpoint(method, handler, pattern);
        return child;
      }

      const subchild = new Node({ typ: ntStatic, label: search.charCodeAt(0), prefix: search });
      const hn = child.addChild(subchild, search);
      hn.setEndpoint(method, handler, pattern);
      return hn;
    }
  }

  addChild(child: Node, prefix: string): Node {
    let search = prefix;
    let hn = child;
    const seg = patNextSegment(search);
    let segStartIdx = seg.start;

    if (seg.typ !== ntStatic) {
      if (seg.typ === ntRegexp) {
        child.prefix = seg.rexpat;
        child.rex = compileRegexp(seg.rexpat);
      }
      if (segStartIdx === 0) {
        child.typ = seg.typ;
        segStartIdx = seg.typ === ntCatchAll ? search.length : seg.end;
        child.tail = seg.tail;
        if (segStartIdx !== search.length) {
          search = search.slice(segStartIdx);
          const nn = new Node({ typ: ntStatic, label: search.charCodeAt(0), prefix: search });
          hn = child.addChild(nn, search);
        }
      } else if (segStartIdx > 0) {
        child.typ = ntStatic;
        child.prefix = search.slice(0, segStartIdx);
        child.rex = null;
        search = search.slice(segStartIdx);
        const nn = new Node({ typ: seg.typ, label: search.charCodeAt(0), tail: seg.tail });
        hn = child.addChild(nn, search);
      }
    }

    const group = this.children[child.typ];
    group.push(child);
    sortNodes(group);
    return hn;
  }

  replaceChild(label: number, tail: number, child: Node): void {
    const group = this.children[child.typ];
    for (let i = 0; i < group.length; i++) {
      if (group[i].label === label && group[i].tail === tail) {
        group[i] = child;
        child.label = label;
        child.tail = tail;
        return;
      }
    }
    throw new Error("chi: replacing missing child");
  }

  getEdge(ntyp: number, label: number, tail: number, prefix: string): Node | null {
    for (const n of this.children[ntyp]) {
      if (n.label === label && n.tail === tail) {
        if (ntyp === ntRegexp && n.prefix !== prefix) continue;
        return n;
      }
    }
    return null;
  }

  setEndpoint(method: number, handler: Handler, pattern: string): void {
    const eps = (this.endpoints ??= new Map());
    const paramKeys = patParamKeys(pattern);
    const value = (m: number): Endpoint => {
      let e = eps.get(m);
      if (!e) eps.set(m, (e = { handler: null, pattern: "", paramKeys: [] }));
      return e;
    };
    if ((method & mSTUB) === mSTUB) value(mSTUB).handler = handler;
    if ((method & mALL) === mALL) {
      Object.assign(value(mALL), { handler, pattern, paramKeys });
      for (const m of methodMap.values()) Object.assign(value(m), { handler, pattern, paramKeys });
    } else {
      Object.assign(value(method), { handler, pattern, paramKeys });
    }
  }

  // ------------------------------------------------------------------ find

  findRoute(rctx: RouteContext, method: number, path: string): Handler | null {
    rctx.routePattern = "";
    rctx.routeParams.keys.length = 0;
    rctx.routeParams.values.length = 0;

    const rn = this.find(rctx, method, path);
    if (rn === null) return null;

    rctx.urlParams.keys.push(...rctx.routeParams.keys);
    rctx.urlParams.values.push(...rctx.routeParams.values);

    const ep = rn.endpoints!.get(method)!;
    if (ep.pattern !== "") {
      rctx.routePattern = ep.pattern;
      rctx.routePatterns.push(ep.pattern);
    }
    return ep.handler;
  }

  private find(rctx: RouteContext, method: number, search: string): Node | null {
    const values = rctx.routeParams.values;
    for (let t = 0; t < 4; t++) {
      const nds = this.children[t];
      if (nds.length === 0) continue;

      let xn: Node | null = null;
      let xsearch = search;
      const label = search.length > 0 ? search.charCodeAt(0) : 0;

      if (t === ntStatic) {
        xn = findEdge(nds, label);
        if (xn === null || !xsearch.startsWith(xn.prefix)) continue;
        xsearch = xsearch.slice(xn.prefix.length);
      } else if (t === ntParam || t === ntRegexp) {
        if (xsearch === "") continue;
        for (const n of nds) {
          xn = n;
          let p = xsearch.indexOf(String.fromCharCode(n.tail));
          if (p < 0) {
            if (n.tail === SLASH) p = xsearch.length;
            else continue;
          } else if (t === ntRegexp && p === 0) {
            continue;
          }
          const value = xsearch.slice(0, p);
          if (value.includes("/")) continue; // never cross a path segment
          if (t === ntRegexp && n.rex !== null && !n.rex.test(value)) continue;

          const prevlen = values.length;
          values.push(value);
          xsearch = xsearch.slice(p);

          if (xsearch.length === 0 && n.leafMatch(rctx, method)) return n;
          const fin = n.find(rctx, method, xsearch);
          if (fin !== null) return fin;

          values.length = prevlen;
          xsearch = search;
        }
        values.push(""); // as in chi: retry the last node with an empty value
      } else {
        values.push(search);
        xn = nds[0];
        xsearch = "";
      }

      if (xn === null) continue;
      if (xsearch.length === 0 && xn.leafMatch(rctx, method)) return xn;
      const fin = xn.find(rctx, method, xsearch);
      if (fin !== null) return fin;
      if (xn.typ > ntStatic && values.length > 0) values.pop();
    }
    return null;
  }

  private leafMatch(rctx: RouteContext, method: number): boolean {
    if (this.endpoints === null) return false;
    const h = this.endpoints.get(method);
    if (h !== undefined && h.handler !== null) {
      rctx.routeParams.keys.push(...h.paramKeys);
      return true;
    }
    for (const m of this.endpoints.keys()) {
      if (m === mALL || m === mSTUB) continue;
      rctx.methodsAllowed |= m;
    }
    rctx.methodNotAllowed = true;
    return false;
  }

  findPattern(pattern: string): boolean {
    for (const nds of this.children) {
      if (nds.length === 0) continue;
      const n = nds[0].typ === ntCatchAll ? nds[0] : findEdge(nds, pattern.charCodeAt(0));
      if (n === null) continue;
      let idx: number;
      switch (n.typ) {
        case ntStatic:
          idx = longestPrefix(pattern, n.prefix);
          if (idx < n.prefix.length) continue;
          break;
        case ntParam:
        case ntRegexp:
          idx = pattern.indexOf("}") + 1;
          break;
        default:
          idx = longestPrefix(pattern, "*");
      }
      const rest = pattern.slice(idx);
      if (rest.length === 0) return true;
      return n.findPattern(rest);
    }
    return false;
  }

  /** Every endpoint-bearing node, for propagating handlers to sub-routers. */
  *walk(): Generator<Node> {
    if (this.endpoints !== null || this.subroutes !== null) yield this;
    for (const group of this.children) for (const c of group) yield* c.walk();
  }
}

const LBRACE = 123, STAR = 42, SLASH = 47;

function compileRegexp(rexpat: string): RegExp {
  try {
    return new RegExp(rexpat);
  } catch {
    throw new Error(`chi: invalid regexp pattern '${rexpat}' in route param`);
  }
}

function findEdge(nds: Node[], label: number): Node | null {
  let i = 0, j = nds.length - 1, idx = 0;
  while (i <= j) {
    idx = i + ((j - i) >> 1);
    if (label > nds[idx].label) i = idx + 1;
    else if (label < nds[idx].label) j = idx - 1;
    else return nds[idx];
  }
  return null;
}

// Array.prototype.sort is stable (ES2019), matching Go's insertion sort on
// short slices; then the '/'-tailed param node moves to the end.
function sortNodes(nds: Node[]): void {
  nds.sort((a, b) => a.label - b.label);
  for (let i = nds.length - 1; i >= 0; i--) {
    if (nds[i].typ > ntStatic && nds[i].tail === SLASH) {
      const last = nds.length - 1;
      [nds[i], nds[last]] = [nds[last], nds[i]];
      return;
    }
  }
}

function longestPrefix(a: string, b: string): number {
  const max = Math.min(a.length, b.length);
  let i = 0;
  while (i < max && a.charCodeAt(i) === b.charCodeAt(i)) i++;
  return i;
}

export interface Segment {
  typ: number;
  key: string;
  rexpat: string;
  tail: number;
  start: number;
  end: number;
}

export function patNextSegment(pattern: string): Segment {
  const ps = pattern.indexOf("{");
  const ws = pattern.indexOf("*");
  if (ps < 0 && ws < 0) return { typ: ntStatic, key: "", rexpat: "", tail: 0, start: 0, end: pattern.length };
  if (ps >= 0 && ws >= 0 && ws < ps) {
    throw new Error("chi: wildcard '*' must be the last pattern in a route, otherwise use a '{param}'");
  }

  if (ps >= 0) {
    let depth = 0, pe = ps;
    for (let i = ps; i < pattern.length; i++) {
      const c = pattern[i];
      if (c === "{") depth++;
      else if (c === "}" && --depth === 0) {
        pe = i;
        break;
      }
    }
    if (pe === ps) throw new Error("chi: route param closing delimiter '}' is missing");

    const inner = pattern.slice(ps + 1, pe);
    pe++;
    const tail = pe < pattern.length ? pattern.charCodeAt(pe) : SLASH;
    const colon = inner.indexOf(":");
    const key = colon < 0 ? inner : inner.slice(0, colon);
    let rexpat = colon < 0 ? "" : inner.slice(colon + 1);
    if (rexpat.length > 0) {
      if (!rexpat.startsWith("^")) rexpat = "^" + rexpat;
      if (!rexpat.endsWith("$")) rexpat += "$";
    }
    return { typ: colon < 0 ? ntParam : ntRegexp, key, rexpat, tail, start: ps, end: pe };
  }

  if (ws < pattern.length - 1) {
    throw new Error("chi: wildcard '*' must be the last value in a route. trim trailing text or use a '{param}' instead");
  }
  return { typ: ntCatchAll, key: "*", rexpat: "", tail: 0, start: ws, end: pattern.length };
}

export function patParamKeys(pattern: string): string[] {
  const keys: string[] = [];
  let pat = pattern;
  for (;;) {
    const seg = patNextSegment(pat);
    if (seg.typ === ntStatic) return keys;
    if (keys.includes(seg.key)) {
      throw new Error(`chi: routing pattern '${pattern}' contains duplicate param key, '${seg.key}'`);
    }
    keys.push(seg.key);
    pat = pat.slice(seg.end);
  }
}
