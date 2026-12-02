import { StrictMode, useState } from 'react';
import { describe, expect, it, vi } from 'vitest';
import { act, render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { Dialog } from '../components/Dialog/Dialog';

const depth = (): number => (window.history.state as { spaceioOverlay?: number } | null)?.spaceioOverlay ?? 0;

/** Opens "Outer", and from inside it "Inner"; "Swap" closes Outer and opens Other at once. */
function App({ onClose = () => {} }: { onClose?: (name: string) => void }) {
  const [shown, setShown] = useState<string[]>([]);
  const close = (name: string) => {
    onClose(name);
    setShown((list) => list.filter((n) => n !== name));
  };
  return (
    <>
      <button type="button" onClick={() => setShown(['Outer'])}>
        Open
      </button>
      {shown.map((name) => (
        <Dialog key={name} label={name} onClose={() => close(name)}>
          <button type="button" onClick={() => setShown((list) => [...list, 'Inner'])}>
            More
          </button>
          <button type="button" onClick={() => setShown(['Other'])}>
            Swap
          </button>
          <button type="button" onClick={() => close(name)}>
            Done
          </button>
        </Dialog>
      ))}
    </>
  );
}

async function back(): Promise<void> {
  await act(async () => {
    window.history.back();
  });
}

describe('useBackToClose (via Dialog)', () => {
  it('Back closes the open dialog instead of leaving the app', async () => {
    const user = userEvent.setup();
    const onClose = vi.fn();
    render(<App onClose={onClose} />);
    const start = depth();

    await user.click(screen.getByRole('button', { name: 'Open' }));
    await waitFor(() => expect(depth()).toBe(start + 1));

    await back();
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(onClose).toHaveBeenCalledTimes(1);
    expect(depth()).toBe(start);
  });

  it('closing with a button removes its history entry again', async () => {
    const user = userEvent.setup();
    const onClose = vi.fn();
    render(<App onClose={onClose} />);
    const start = depth();

    await user.click(screen.getByRole('button', { name: 'Open' }));
    await waitFor(() => expect(depth()).toBe(start + 1));
    const length = window.history.length;
    await user.click(screen.getByRole('button', { name: 'Done' }));

    await waitFor(() => expect(depth()).toBe(start));
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
    expect(onClose).toHaveBeenCalledTimes(1);
    // The entry is now a forward step; a further dialog reuses that slot.
    await user.click(screen.getByRole('button', { name: 'Open' }));
    await waitFor(() => expect(depth()).toBe(start + 1));
    expect(window.history.length).toBe(length);
    await back();
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  });

  it('Back closes nested dialogs one at a time, innermost first', async () => {
    const user = userEvent.setup();
    render(<App />);
    const start = depth();

    await user.click(screen.getByRole('button', { name: 'Open' }));
    await waitFor(() => expect(depth()).toBe(start + 1));
    await user.click(screen.getByRole('button', { name: 'More' }));
    await waitFor(() => expect(depth()).toBe(start + 2));

    await back();
    await waitFor(() => expect(screen.queryByRole('dialog', { name: 'Inner' })).not.toBeInTheDocument());
    expect(screen.getByRole('dialog', { name: 'Outer' })).toBeInTheDocument();

    await back();
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(depth()).toBe(start);
  });

  it('a dialog opened as another closes stays open', async () => {
    const user = userEvent.setup();
    render(<App />);
    const start = depth();

    await user.click(screen.getByRole('button', { name: 'Open' }));
    await waitFor(() => expect(depth()).toBe(start + 1));
    await user.click(screen.getByRole('button', { name: 'Swap' }));

    // Outer's entry is popped first; Other then pushes its own.
    await waitFor(() => expect(depth()).toBe(start + 1));
    await new Promise((resolve) => setTimeout(resolve, 20));
    expect(screen.getByRole('dialog', { name: 'Other' })).toBeInTheDocument();

    await back();
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(depth()).toBe(start);
  });

  it('pushes a single entry under StrictMode', async () => {
    const user = userEvent.setup();
    render(
      <StrictMode>
        <App />
      </StrictMode>,
    );
    const start = depth();
    const length = window.history.length;

    await user.click(screen.getByRole('button', { name: 'Open' }));
    await waitFor(() => expect(depth()).toBe(start + 1));
    await new Promise((resolve) => setTimeout(resolve, 20));
    expect(depth()).toBe(start + 1);
    expect(window.history.length).toBeLessThanOrEqual(length + 1);

    await back();
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  });
});
