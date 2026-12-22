const paths = {
  commit: "M2 12h5m10 0h5M17 12a5 5 0 1 1-10 0 5 5 0 1 1 10 0",
  clipboard: "M9 5H5v17h14V5h-4M9 2h6v5H9z",
  tag: "M3 3h9l10 10-9 9L3 12zM9 7.5a1.5 1.5 0 1 1-3 0 1.5 1.5 0 1 1 3 0",
  undo: "M9 5 3 11l6 6M3 11h11a7 7 0 0 1 7 7",
  redo: "m15 5 6 6-6 6m6-6H10a7 7 0 0 0-7 7",
  refresh: "M21 4v6h-6m6 0a9 9 0 1 0-1 7",
  fetch: "M6 17a5 5 0 0 1 0-10 6.5 6.5 0 0 1 12 1 4.5 4.5 0 0 1 0 9M12 10v11m-4-4 4 4 4-4",
  down: "M12 4v16m-7-7 7 7 7-7",
  up: "M12 20V4m-7 7 7-7 7 7",
  branch:
    "M6 8v8m0-2c0-5 12 0 12-6M9 5a3 3 0 1 1-6 0 3 3 0 1 1 6 0M21 5a3 3 0 1 1-6 0 3 3 0 1 1 6 0M9 19a3 3 0 1 1-6 0 3 3 0 1 1 6 0",
  merge:
    "M6 8v8M18 16c0-6-12-2-12-8M9 5a3 3 0 1 1-6 0 3 3 0 1 1 6 0M9 19a3 3 0 1 1-6 0 3 3 0 1 1 6 0M21 19a3 3 0 1 1-6 0 3 3 0 1 1 6 0",
  commands: "M9 9H6a3 3 0 1 1 3-3v12a3 3 0 1 1-3-3h12a3 3 0 1 1-3 3V6a3 3 0 1 1 3 3H9",
  settings:
    "M10 2h4l.6 2.5 2 .9 2.3-1.3 2.9 4.9-2.1 1.7v2.6l2.1 1.7-2.9 4.9-2.3-1.3-2 .9L14 22h-4l-.6-2.5-2-.9-2.3 1.3L2.2 15l2.1-1.7v-2.6L2.2 9l2.9-4.9 2.3 1.3 2-.9ZM15.5 12a3.5 3.5 0 1 1-7 0 3.5 3.5 0 1 1 7 0",
  stash: "M4 14v6h16v-6M12 3v12m-5-5 5 5 5-5",
  pop: "M4 14v6h16v-6M12 15V3M7 8l5-5 5 5",
  terminal: "M3 4h18v16H3zM7 9l3 3-3 3m6 0h4",
  tree: "M3 3h6v5H3zM6 8v11h7M6 11h7M13 9h8v4h-8zM13 17h8v4h-8z",
  filter:
    "M3 7h4m4 0h10M3 17h10m4 0h4M11 7a2 2 0 1 1-4 0 2 2 0 1 1 4 0M17 17a2 2 0 1 1-4 0 2 2 0 1 1 4 0",
  search: "M17 10a7 7 0 1 1-14 0 7 7 0 1 1 14 0m-2 5 6 6",
  profile: "M16 8a4 4 0 1 1-8 0 4 4 0 1 1 8 0M4 21a8 7 0 0 1 16 0",
  chevron: "m6 9 6 6 6-6",
};

export function ToolbarIcon({ name }: { name: keyof typeof paths }) {
  return (
    <svg
      aria-hidden="true"
      width="17"
      height="17"
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      strokeWidth="1.8"
      strokeLinecap="round"
      strokeLinejoin="round"
    >
      <path d={paths[name]} />
    </svg>
  );
}
