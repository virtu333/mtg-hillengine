/** Each format's name and dot color. The switch and every format mark use these. */
export const FORMAT_LOOK: Record<string, { name: string; color: string }> = {
  standard: { name: 'Standard', color: '#2B59C3' },
  modern: { name: 'Modern', color: '#7A3FB0' },
  pioneer: { name: 'Pioneer', color: '#C25E1F' },
  limited: { name: 'Limited', color: '#2E7D4F' },
};
export const formatName = (f?: string) => (f ? FORMAT_LOOK[f]?.name ?? f : 'Standard');

export function FormatDot({ format, size = 8 }: { format?: string; size?: number }) {
  return <span className="fdot" aria-hidden="true" style={{ width: size, height: size, background: FORMAT_LOOK[format ?? 'standard']?.color ?? 'var(--muted)' }} />;
}

