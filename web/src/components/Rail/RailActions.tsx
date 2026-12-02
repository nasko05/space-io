import { createContext, useContext } from 'react';

/**
 * App-wide actions the rail offers on every surface (reader, shelf, preview).
 * Provided once by App so the surfaces don't have to thread them through.
 * Keep the provided value memoised: the rail is `memo`-ised.
 */
export interface RailActions {
  onOpenSearch?: () => void;
  onOpenUpload?: () => void;
  /** Move the calendar by whole months (-1 / +1). */
  onShiftMonth?: (delta: number) => void;
  onLock?: () => void;
}

export const RailActionsContext = createContext<RailActions>({});

export function useRailActions(): RailActions {
  return useContext(RailActionsContext);
}
