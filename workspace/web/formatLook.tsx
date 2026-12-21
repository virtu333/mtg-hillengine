/** Each format's name and dot color. The switch and every format mark use these. */
export const FORMAT_LOOK: Record<string, { name: string; color: string }> = {
  standard: { name: 'Standard', color: '#6E97E8' },
  modern: { name: 'Modern', color: '#B585E4' },
  pioneer: { name: 'Pioneer', color: '#E58A4E' },
  limited: { name: 'Limited', color: '#63B883' },
};
export const formatName = (f?: string) => (f ? FORMAT_LOOK[f]?.name ?? f : 'Standard');

export function FormatDot({ format, size = 8 }: { format?: string; size?: number }) {
  return <span className="fdot" aria-hidden="true" style={{ width: size, height: size, background: FORMAT_LOOK[format ?? 'standard']?.color ?? 'var(--muted)' }} />;
}

