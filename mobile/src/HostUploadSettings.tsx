import React, { useEffect, useState } from 'react';
import type { MachineView } from './useShellfox';
import { ActionMenu } from './ActionMenu';
import { Button } from './ui';

/** The host's `uploadDeleteHours` choices; 0 keeps uploads. */
export const uploadRetentionChoices = [
  { hours: 1, title: '1 hour' },
  { hours: 24, title: '1 day' },
  { hours: 168, title: '7 days' },
  { hours: 720, title: '30 days' },
  { hours: 0, title: 'Never' },
] as const;

function title(hours: number) {
  return uploadRetentionChoices.find(choice => choice.hours === hours)?.title ?? `${hours} hours`;
}

/** Hidden on a host that predates the setting, which can't answer for it. */
export function HostUploadSettings({ machine, run, disabled }: {
  machine: MachineView;
  run: (action: () => Promise<unknown>) => void;
  disabled: boolean;
}) {
  const [hours, setHours] = useState<number | null>(null);
  const [open, setOpen] = useState(false);
  useEffect(() => {
    let current = true;
    void machine.client.getUploadDeleteHours().then(result => {
      if (current && result.ok) setHours(result.value.hours);
    });
    return () => { current = false; };
  }, [machine.client]);
  if (hours === null) return null;
  const save = (next: number) => run(async () => {
    const result = await machine.client.setUploadDeleteHours({ hours: next });
    if (!result.ok) throw new Error(result.error.message);
    setHours(result.value.hours);
  });
  return (
    <>
      <Button title={`Delete terminal uploads after: ${title(hours)}`} subtle disabled={disabled}
        onPress={() => setOpen(true)} />
      {open && (
        <ActionMenu
          menu={{
            title: 'Delete terminal uploads after',
            actions: uploadRetentionChoices
              .filter(choice => choice.hours !== hours)
              .map(choice => ({ title: choice.title, action: () => save(choice.hours) })),
          }}
          close={() => setOpen(false)}
        />
      )}
    </>
  );
}
