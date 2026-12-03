/**
 * The Bazel mark, for a node that is a Bazel target rather than a ciabatta
 * step: a target named as a dependency under `build_backend: bazel`/`mixed`,
 * or a step written with `bazel:`.
 *
 * Drawn inline — four of the mark's green facets — so it needs no asset and
 * reads the same on a light or dark canvas.
 */

import { Box } from "@mui/material";

export function BazelIcon({
  size = 14,
  label,
}: {
  size?: number;
  /** The target, for the tooltip. */
  label?: string | null;
}) {
  return (
    <Box
      component="span"
      title={label ? `Bazel target ${label}` : "Bazel target"}
      aria-label="Bazel target"
      role="img"
      sx={{ display: "inline-flex", lineHeight: 0, flexShrink: 0 }}
    >
      <svg width={size} height={size} viewBox="0 0 24 24" aria-hidden="true">
        {/* Top left and top right leaves. */}
        <path d="M6.5 1 12 6.5 6.5 12 1 6.5Z" fill="#76D275" />
        <path d="M17.5 1 23 6.5 17.5 12 12 6.5Z" fill="#76D275" />
        {/* The centre facet, and the two sides falling away beneath. */}
        <path d="M12 6.5 17.5 12 12 17.5 6.5 12Z" fill="#43A047" />
        <path d="M1 6.5 6.5 12V17.5L1 12Z" fill="#43A047" />
        <path d="M23 6.5V12L17.5 17.5V12Z" fill="#2E7D32" />
        <path d="M6.5 12 12 17.5V23L6.5 17.5Z" fill="#2E7D32" />
        <path d="M17.5 12V17.5L12 23V17.5Z" fill="#1B5E20" />
      </svg>
    </Box>
  );
}
