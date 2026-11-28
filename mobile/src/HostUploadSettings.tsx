import React, { useState } from 'react';
import type { MachineView, ShellfoxModel } from './useShellfox';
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

export function HostUploadSettings({ machine, refresh, run, disabled }: {
  machine: MachineView;
  refresh: ShellfoxModel['refresh'];
  run: (action: () => Promise<unknown>) => void;
  disabled: boolean;
}) {
  const [open, setOpen] = useState(false);
  const hours = machine.snapshot?.settings.uploadDeleteHours ?? 24;
  const save = (next: number) => run(async () => {
    const result = await machine.client.setUploadDeleteHours({ hours: next });
    if (!result.ok) throw new Error(result.error.message);
    await refresh(machine.client);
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
