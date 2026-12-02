import { describe, expect, it, vi } from 'vitest';
import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { SpaceShell } from './SpaceShell';

describe('SpaceShell', () => {
  it('shows the mode as status text and locks only from the labelled Lock button', async () => {
    const user = userEvent.setup();
    const onLock = vi.fn();
    render(
      <SpaceShell mode="reading" onLock={onLock} onToggleTheme={vi.fn()}>
        <p>content</p>
      </SpaceShell>,
    );
    // The mode label used to be a button that locked the session.
    expect(screen.queryByRole('button', { name: 'reading' })).not.toBeInTheDocument();
    expect(screen.getByText('reading')).toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: 'Lock' }));
    expect(onLock).toHaveBeenCalledTimes(1);
  });

  it('labels the theme toggle with what it will do', () => {
    render(
      <SpaceShell theme="dark" onToggleTheme={vi.fn()}>
        <p>content</p>
      </SpaceShell>,
    );
    expect(screen.getByRole('button', { name: 'Switch to light theme' })).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Lock' })).not.toBeInTheDocument();
  });
});
