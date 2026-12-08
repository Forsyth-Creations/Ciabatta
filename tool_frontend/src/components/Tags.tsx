/**
 * Tags on runs and watch sessions: chips you add and remove in place, and a
 * filter that narrows a list to the ones carrying them.
 *
 * The daemon stores the tags with the run or session, so they survive a
 * restart, and treats them case-insensitively — "Nightly" and "nightly" are
 * one tag — which the filter here matches.
 */

import { useEffect, useState } from "react";
import {
  Autocomplete,
  Box,
  Chip,
  IconButton,
  Stack,
  TextField,
  Tooltip,
} from "@mui/material";
import AddIcon from "@mui/icons-material/Add";
import LocalOfferOutlinedIcon from "@mui/icons-material/LocalOfferOutlined";

/** Whether `tags` carries every tag in `wanted`, ignoring case. */
export function hasAllTags(tags: string[] | undefined, wanted: string[]) {
  const have = (tags ?? []).map((t) => t.toLowerCase());
  return wanted.every((w) => have.includes(w.toLowerCase()));
}

/** Every tag across a list, once each, sorted — for suggestions. */
export function tagsIn(items: { tags?: string[] }[] | undefined): string[] {
  const seen = new Map<string, string>();
  for (const item of items ?? []) {
    for (const tag of item.tags ?? []) {
      if (!seen.has(tag.toLowerCase())) seen.set(tag.toLowerCase(), tag);
    }
  }
  return [...seen.values()].sort((a, b) =>
    a.toLowerCase().localeCompare(b.toLowerCase()),
  );
}

/**
 * A row of tag chips with a "+" to add one and an ✕ on each to remove it.
 *
 * Changes show at once, then go to the daemon through `onChange`, which
 * replaces the whole list. Clicking a chip calls `onPick` when given — the
 * list pages use that to filter by it.
 */
export function TagEditor({
  tags,
  suggestions = [],
  onChange,
  onPick,
  size = "small",
}: {
  tags: string[] | undefined;
  suggestions?: string[];
  onChange: (tags: string[]) => void;
  onPick?: (tag: string) => void;
  size?: "small" | "medium";
}) {
  const [local, setLocal] = useState<string[]>(tags ?? []);
  const [adding, setAdding] = useState(false);
  const [draft, setDraft] = useState("");

  // Follow the daemon's copy whenever it changes underneath.
  const key = JSON.stringify(tags ?? []);
  useEffect(() => setLocal(JSON.parse(key)), [key]);

  const commit = (next: string[]) => {
    setLocal(next);
    onChange(next);
  };

  const add = (value: string) => {
    const tag = value.trim();
    setDraft("");
    setAdding(false);
    if (!tag || local.some((t) => t.toLowerCase() === tag.toLowerCase())) {
      return;
    }
    commit([...local, tag]);
  };

  const options = suggestions.filter(
    (s) => !local.some((t) => t.toLowerCase() === s.toLowerCase()),
  );

  return (
    <Stack
      direction="row"
      spacing={0.5}
      alignItems="center"
      flexWrap="wrap"
      useFlexGap
      // Clicks in here are about tags, not the row the editor sits in.
      onClick={(event) => event.stopPropagation()}
    >
      {local.map((tag) => (
        <Chip
          key={tag}
          size={size}
          color="primary"
          variant="outlined"
          icon={<LocalOfferOutlinedIcon />}
          label={tag}
          onClick={onPick ? () => onPick(tag) : undefined}
          onDelete={() => commit(local.filter((t) => t !== tag))}
        />
      ))}
      {adding ? (
        <Autocomplete
          freeSolo
          autoHighlight
          size="small"
          options={options}
          inputValue={draft}
          onInputChange={(_, value) => setDraft(value)}
          onChange={(_, value) => {
            if (typeof value === "string") add(value);
          }}
          sx={{ width: 180 }}
          renderInput={(params) => (
            <TextField
              {...params}
              autoFocus
              placeholder="New tag"
              onBlur={() => add(draft)}
              onKeyDown={(event) => {
                if (event.key === "Escape") {
                  setDraft("");
                  setAdding(false);
                }
              }}
              slotProps={{
                htmlInput: { ...params.inputProps, "aria-label": "New tag" },
              }}
            />
          )}
        />
      ) : (
        <Tooltip title="Add a tag, to find this again later">
          <Box component="span">
            <IconButton
              size="small"
              aria-label="Add a tag"
              onClick={() => setAdding(true)}
              sx={{ p: 0.25 }}
            >
              {local.length === 0 ? (
                <LocalOfferOutlinedIcon sx={{ fontSize: 16 }} />
              ) : (
                <AddIcon sx={{ fontSize: 16 }} />
              )}
            </IconButton>
          </Box>
        </Tooltip>
      )}
    </Stack>
  );
}

/**
 * "Filter by tag": pick (or type) tags, and the list shows only what carries
 * all of them.
 */
export function TagFilter({
  value,
  onChange,
  options,
}: {
  value: string[];
  onChange: (tags: string[]) => void;
  options: string[];
}) {
  return (
    <Autocomplete
      multiple
      freeSolo
      size="small"
      options={options}
      value={value}
      onChange={(_, next) =>
        onChange(
          (next as string[]).map((t) => t.trim()).filter((t) => t.length > 0),
        )
      }
      sx={{ minWidth: 260 }}
      renderInput={(params) => (
        <TextField
          {...params}
          label="Filter by tag"
          placeholder={value.length ? "" : "nightly, flaky…"}
        />
      )}
    />
  );
}
