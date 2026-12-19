export function ThemeBadge({ themeId }: { themeId: number }) {
  return (
    <span className="badge theme" title={`This passage is part of a theme that repeats in the piece (theme #${themeId + 1})`}>
      ★ Recurring theme
    </span>
  )
}
