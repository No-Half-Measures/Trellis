export function fileMatcher(query: string) {
  const words = query.toLowerCase().replace(/\\/g, "/").match(/\S+/g);
  if (!words) return null;
  return (file: { path: string; oldPath: string | null }) => {
    const path = file.path.toLowerCase();
    const oldPath = file.oldPath?.toLowerCase();
    return words.every((word) => path.includes(word) || oldPath?.includes(word));
  };
}

export function FileFilter({
  value,
  onChange,
}: {
  value: string;
  onChange: (value: string) => void;
}) {
  return (
    <input
      className="file-filter"
      placeholder="Filter files"
      aria-label="Filter files"
      value={value}
      onChange={(e) => onChange(e.currentTarget.value)}
      onKeyDown={(e) => {
        if (e.key === "Escape" && value) {
          e.stopPropagation();
          onChange("");
        }
      }}
    />
  );
}
