// @vitest-environment jsdom
import React, { type ReactNode } from 'react';
import '@testing-library/jest-dom/vitest';
import { act, cleanup, fireEvent, render, screen } from '@testing-library/react';
import { afterEach, expect, it, vi } from 'vitest';
import { ImageViewer } from './ImageViewer';
import { filePreviewDocument } from './file-preview-document';

type Touch = { locationX: number; locationY: number };
type Handler = (event: { nativeEvent: { touches: Touch[] } }) => void;
interface ViewProps {
  children?: ReactNode;
  testID?: string;
  style: { transform?: object[] };
  onLayout: (event: { nativeEvent: { layout: { width: number; height: number } } }) => void;
  onResponderStart: Handler;
  onResponderMove: Handler;
  onResponderEnd: Handler;
  onResponderTerminate: () => void;
}
let viewport: ViewProps;
let transform: object[] | undefined;
vi.mock('./ui', () => ({ useUi: () => ({ colors: {} }) }));
vi.mock('react-native', () => ({
  View: (props: ViewProps) => {
    if (props.testID === 'image-viewport') viewport = props;
    if (props.testID === 'image-transform') transform = props.style.transform;
    return <div>{props.children}</div>;
  },
  Image: ({ onLoad, onError }: { onLoad: (event: { nativeEvent: { source: { width: number; height: number } } }) => void; onError: () => void }) =>
    <img alt="sample" onLoad={() => onLoad({ nativeEvent: { source: { width: 800, height: 400 } } })} onError={onError} />,
  Pressable: ({ children, accessibilityLabel, onPress, disabled }: { children: ReactNode; accessibilityLabel: string; onPress: () => void; disabled: boolean }) =>
    <button aria-label={accessibilityLabel} onClick={onPress} disabled={disabled}>{children}</button>,
  Text: ({ children }: { children: ReactNode }) => <span>{children}</span>,
}));
afterEach(cleanup);
const layout = (width = 300, height = 400) => act(() => viewport.onLayout({ nativeEvent: { layout: { width, height } } }));
const touch = (handler: Handler, ...points: [number, number][]) => act(() => handler({ nativeEvent: {
  touches: points.map(([locationX, locationY]) => ({ locationX, locationY })),
} }));
function position(scale: number, x = 0, y = 0) {
  expect(transform).toEqual([{ translateX: x }, { translateY: y }, { scale }]);
}
function setup() {
  const onError = vi.fn();
  render(<ImageViewer path="sample.png" uri="data:image/png;base64,AAAA" onError={onError} />);
  layout(); fireEvent.load(screen.getByRole('img'));
  return onError;
}
it('limits button zoom, fits on demand and forwards native decode errors', () => {
  const error = setup();
  const plus = screen.getByLabelText('Zoom in'), minus = screen.getByLabelText('Zoom out');
  position(1);
  for (let i = 0; i < 4; i++) fireEvent.click(minus);
  expect(minus).toBeDisabled(); position(0.25);
  fireEvent.click(screen.getByLabelText('Fit image, 25%')); position(1);
  fireEvent.click(plus); position(1.5);
  fireEvent.click(minus); position(1);
  for (let i = 0; i < 6; i++) fireEvent.click(plus);
  expect(plus).toBeDisabled(); position(8);
  fireEvent.click(screen.getByLabelText('Fit image, 800%')); position(1);
  fireEvent.error(screen.getByRole('img')); expect(error).toHaveBeenCalledWith('This image could not be displayed.');
});
it('anchors the pinch, switches to one-finger pan and clamps to the contained image', () => {
  setup();
  touch(viewport.onResponderStart, [50, 200], [150, 200]);
  touch(viewport.onResponderMove, [0, 200], [200, 200]); position(2, 50);
  touch(viewport.onResponderEnd, [200, 200]);
  touch(viewport.onResponderMove, [0, 320]); position(2, -150);
  act(() => viewport.onResponderTerminate());
  touch(viewport.onResponderMove, [210, 120]); position(2, -150);
  layout(400, 300); position(1);
});
it.each(['image', 'svg'] as const)('fits the %s WebView into the same gesture surface without enabling scripts', kind => {
  const html = filePreviewDocument('', kind, '', '');
  expect(html).toContain('object-fit:contain'); expect(html).toContain('sandbox=""');
  render(<ImageViewer><div>preview</div></ImageViewer>); layout();
  touch(viewport.onResponderStart, [100, 200], [200, 200]);
  touch(viewport.onResponderMove, [50, 200], [250, 200]); position(2);
  touch(viewport.onResponderMove, [140, 200], [160, 200]); position(0.25);
});
