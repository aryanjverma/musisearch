export function ThemeBadge({ themeId }: { themeId: number }) {
  return (
    <span className="meta-theme" title={`Recurring theme #${themeId + 1}`}>
      theme
    </span>
  )
}