import { z } from 'zod';
import { parseTerminalFileTarget, type TerminalFileTarget } from '../shared/terminal-file-links';
import { FILE_LINK_CONTEXT_BYTES, FILE_LINK_CONTEXT_LINES, fileLinkContextBytes } from '../shared/file-schemas';
import { positiveDecimalSchema } from '../rust-client/identifiers';

const fileLinkEvent = z.object({
  terminalHandle: positiveDecimalSchema,
  text: z.string().max(8192),
});

/** Visible lines around the link, nearest first, within the host's context limits. */
function linkContext(lines: string[]): string[] {
  const context: string[] = [];
  let bytes = 0;
  for (const raw of lines) {
    const line = raw.replace(/[\x00-\x1f\x7f]/g, ' ').trimEnd();
    if (!line.trim()) continue;
    bytes += fileLinkContextBytes([line]);
    if (context.length === FILE_LINK_CONTEXT_LINES || bytes > FILE_LINK_CONTEXT_BYTES) break;
    context.push(line);
  }
  return context;
}

// Native sends the target at the tapped cell on the first line, then the text around it.
// Validate both before opening Files.
export function nativeFileLink(event: unknown, terminalHandle: string): TerminalFileTarget | null {
  const parsed = fileLinkEvent.safeParse(event);
  if (!parsed.success || parsed.data.terminalHandle !== terminalHandle) return null;
  const [first = '', ...rest] = parsed.data.text.split(/\r?\n/);
  const target = parseTerminalFileTarget(first);
  return target && { ...target, context: linkContext(rest) };
}
