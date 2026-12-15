import type { ReactNode } from "react";

/** Lightweight line tokenizer for code blocks (keywords/strings/numbers/
 *  comments/function calls) with GitHub-style token colors via CSS classes
 *  (.tok-kw/.tok-str/.tok-num/.tok-com/.tok-fn), themed by [data-theme].
 *  Renders React nodes only — model/code text can never inject markup. */
const KEYWORDS = new Set(
  "const let var function return import from export default if else for while do switch case break continue new class extends implements interface type enum impl pub fn struct trait match async await yield throw throws try catch finally in of typeof instanceof void delete as use mod mut ref self Self super true false null undefined print def lambda with pass raise except global nonlocal assert del is and or not elif public private protected static final abstract async defer go chan select range map var func package type string int bool boolean float double char long short byte char void this".split(" ")
);
const HASH_COMMENT_LANGS = new Set(["python", "py", "sh", "bash", "zsh", "yaml", "yml", "toml", "ruby", "rb", "perl", "pl", "r"]);

export function highlightLine(line: string, lang: string, keyPrefix: string): ReactNode[] {
  const hashComments = HASH_COMMENT_LANGS.has(lang.toLowerCase());
  const re = hashComments
    ? /(\/\/.*$|#.*$|\/\*.*?\*\/)|("(?:[^"\\]|\\.)*"|'(?:[^'\\]|\\.)*'|`(?:[^`\\]|\\.)*`)|\b(\d[\d_]*(?:\.\d+)?)\b|([A-Za-z_]\w*)(?=\s*\()|([A-Za-z_]\w*)/g
    : /(\/\/.*$|\/\*.*?\*\/)|("(?:[^"\\]|\\.)*"|'(?:[^'\\]|\\.)*'|`(?:[^`\\]|\\.)*`)|\b(\d[\d_]*(?:\.\d+)?)\b|([A-Za-z_]\w*)(?=\s*\()|([A-Za-z_]\w*)/g;
  const parts: ReactNode[] = [];
  let last = 0;
  let m: RegExpExecArray | null;
  let i = 0;
  while ((m = re.exec(line)) !== null) {
    if (m.index > last) parts.push(line.slice(last, m.index));
    const [tok, com, str, num, fn, word] = m;
    const cls = com ? "tok-com" : str ? "tok-str" : num ? "tok-num" : fn ? "tok-fn" : word && KEYWORDS.has(word) ? "tok-kw" : undefined;
    parts.push(cls ? <span key={`${keyPrefix}-${i++}`} className={cls}>{tok}</span> : tok);
    last = m.index + tok.length;
    if (tok.length === 0) re.lastIndex++;
  }
  if (last < line.length) parts.push(line.slice(last));
  return parts;
}

export function codeLineNumbersEnabled(): boolean {
  try { return localStorage.getItem("zcode-code-line-numbers") !== "0"; } catch { return true; }
}

/** Render a code block's lines with optional line numbers + highlighting. */
export function renderCodeLines(text: string, lang: string, numbered: boolean, keyPrefix = "code"): ReactNode {
  return text.split("\n").map((line, li) => (
    <span key={`${keyPrefix}-${li}`} className="code-line">
      {numbered && <span className="code-ln">{li + 1}</span>}
      {highlightLine(line, lang, `${keyPrefix}-${li}`)}
      {line === "" ? " " : null}
    </span>
  ));
}
