import React, { useMemo, useRef, useState, type ReactNode } from 'react';
import { Image, Pressable, Text, View, type GestureResponderEvent } from 'react-native';
import { useUi } from './ui';

const fit = { scale: 1, x: 0, y: 0 };
const minScale = 0.25;
const maxScale = 8;
type Size = { width: number; height: number };
type Props = { children: ReactNode } | { path: string; uri: string; onError: (message: string) => void };

function contact(event: GestureResponderEvent, viewport: Size) {
  const [a, b] = event.nativeEvent.touches;
  if (!a) return null;
  return {
    x: (a.locationX + (b ?? a).locationX - viewport.width) / 2,
    y: (a.locationY + (b ?? a).locationY - viewport.height) / 2,
    distance: b ? Math.hypot(b.locationX - a.locationX, b.locationY - a.locationY) : 0,
  };
}

function constrain(offset: number, content: number, viewport: number) {
  const limit = Math.max(0, (content - viewport) / 2);
  return Math.max(-limit, Math.min(limit, offset));
}

export function ImageViewer(props: Props) {
  const { colors } = useUi();
  const uri = 'uri' in props ? props.uri : undefined;
  const source = useMemo(() => ({ uri }), [uri]);
  const [view, setView] = useState(fit);
  const viewport = useRef<Size>({ width: 0, height: 0 });
  const image = useRef<Size | null>(null);
  const previous = useRef<ReturnType<typeof contact>>(null);

  function change(factor: number, from: { x: number; y: number } = fit, to = from) {
    const { width, height } = viewport.current;
    const size = image.current ?? viewport.current;
    if (!width || !height || !size.width || !size.height) return;
    const contain = Math.min(width / size.width, height / size.height);
    setView(current => {
      const scale = Math.min(maxScale, Math.max(minScale, current.scale * factor));
      if (scale === 1) return fit;
      // Keep the image point under the pinch midpoint as the fingers move.
      const ratio = scale / current.scale;
      return {
        scale,
        x: constrain(to.x + (current.x - from.x) * ratio, size.width * contain * scale, width),
        y: constrain(to.y + (current.y - from.y) * ratio, size.height * contain * scale, height),
      };
    });
  }
  function start(event: GestureResponderEvent) {
    previous.current = contact(event, viewport.current);
  }
  function move(event: GestureResponderEvent) {
    const from = previous.current, to = contact(event, viewport.current);
    previous.current = to;
    if (!from || !to || Boolean(from.distance) !== Boolean(to.distance)) return;
    change(from.distance ? to.distance / from.distance : 1, from, to);
  }
  function control(label: string, text: string, disabled: boolean, onPress: () => void) {
    return <Pressable accessibilityRole="button" accessibilityLabel={label} disabled={disabled} onPress={onPress}
      style={{ minWidth: 44, height: 36, alignItems: 'center', justifyContent: 'center', opacity: disabled ? 0.4 : 1 }}>
      <Text style={{ color: colors.text, fontSize: text.length === 1 ? 20 : 13 }}>{text}</Text>
    </Pressable>;
  }
  const percent = `${Math.round(view.scale * 100)}%`;
  return <View style={{ flex: 1 }}>
    <View testID="image-viewport" pointerEvents="box-only" style={{ flex: 1, overflow: 'hidden' }}
      onLayout={({ nativeEvent: { layout } }) => {
        if (layout.width === viewport.current.width && layout.height === viewport.current.height) return;
        viewport.current = layout;
        previous.current = null;
        setView(fit);
      }}
      onStartShouldSetResponder={() => true} onResponderStart={start} onResponderMove={move} onResponderEnd={start}
      onResponderTerminate={() => { previous.current = null; }}>
      <View testID="image-transform" style={{ flex: 1, transform: [{ translateX: view.x }, { translateY: view.y }, { scale: view.scale }] }}>
        {'children' in props ? props.children : <Image testID="file-image" accessibilityLabel={props.path} source={source}
          resizeMode="contain" style={{ flex: 1, width: '100%' }} onLoad={event => { image.current = event.nativeEvent.source; }}
          onError={() => props.onError('This image could not be displayed.')} />}
      </View>
    </View>
    <View style={{ flexDirection: 'row', justifyContent: 'center', backgroundColor: colors.panel }}>
      {control('Zoom out', '−', view.scale === minScale, () => change(1 / 1.5))}
      {control(`Fit image, ${percent}`, percent, view.scale === 1, () => setView(fit))}
      {control('Zoom in', '+', view.scale === maxScale, () => change(1.5))}
    </View>
  </View>;
}
