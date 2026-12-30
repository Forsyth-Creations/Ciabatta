/**
 * The run graph's "View" switches, remembered between visits — for every run
 * and project, since they are about how somebody likes to read a graph.
 */

import { useCallback, useState } from "react";

const PREFIX = "ciabatta-graph-view-";

/**
 * One switch, as `useState` would hold it. Only a switch somebody has set is
 * stored, so one left alone follows its default, whatever that becomes.
 */
export function useGraphSwitch<T extends boolean | null>(
  name: string,
  initial: T,
): [T | boolean, (on: boolean) => void] {
  const [on, setOn] = useState<T | boolean>(() => {
    try {
      const stored = localStorage.getItem(PREFIX + name);
      return stored === null ? initial : stored === "true";
    } catch {
      return initial;
    }
  });
  const set = useCallback(
    (next: boolean) => {
      try {
        localStorage.setItem(PREFIX + name, String(next));
      } catch {
        // A private window: it just won't be remembered.
      }
      setOn(next);
    },
    [name],
  );
  return [on, set];
}
