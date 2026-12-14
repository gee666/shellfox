import { it, expect } from 'vitest';
import { nativeEventSchema, pathSchema, requestEnvelopeSchema, requestSchemas, settingsSchema } from './schemas';
import { settings as defaultSettings } from '../session-fixtures';
it('accepts terminal Ctrl+Space NUL without loosening other fields or input byte bounds', () => {
  const id = 'c36951c8-03f5-49c7-bb11-ad8828044a31';
  const identity = { tabId: id, generation: id, controlEpoch: 1 };
  for (const data of ['\u0000', 'A\u0000B', '\u0000'.repeat(65536), '雪'.repeat(21845)]) {
    expect(requestSchemas.writeTerminal.parse({ ...identity, data }).data).toBe(data);
  }
  for (const data of ['', '\u0000'.repeat(65537), '雪'.repeat(21846)]) {
    expect(requestSchemas.writeTerminal.safeParse({ ...identity, data }).success).toBe(false);
  }
  expect(requestSchemas.writeTerminal.safeParse({ ...identity, controlEpoch: 0, data: '\u0000' }).success).toBe(false);
  expect(requestSchemas.writeTerminal.safeParse({ ...identity, data: '\u0000', binary: true }).success).toBe(false);
  expect(requestSchemas.createSession.safeParse({ cwd: '/tmp/\u0000', requestId: id }).success).toBe(false);
  expect(requestSchemas.renameSession.safeParse({ sessionId: id, title: 'a\u0000b' }).success).toBe(false);
  expect(requestSchemas.setTerminalEnv.safeParse({ env: [{ name: 'A', value: '\u0000' }] }).success).toBe(false);
  expect(requestSchemas.writeFile.safeParse({ path: 'file.txt', text: '\u0000', revision: 'a'.repeat(64) }).success).toBe(false);
});
it('rejects unexpected IPC fields and arbitrary methods', () => {
  expect(requestEnvelopeSchema.safeParse({version:1,method:'execute',payload:{}}).success).toBe(false);
  expect(requestSchemas.createSession.safeParse({cwd:'C:\\work',requestId:'c36951c8-03f5-49c7-bb11-ad8828044a31',command:'evil'}).success).toBe(false);
});
it('accepts only a strict session id for deleteSession', () => {
  const sessionId = 'c36951c8-03f5-49c7-bb11-ad8828044a31';
  expect(requestSchemas.deleteSession.safeParse({sessionId}).success).toBe(true);
  expect(requestSchemas.deleteSession.safeParse({sessionId:'1'}).success).toBe(false);
  expect(requestSchemas.deleteSession.safeParse({sessionId,force:true}).success).toBe(false);
  expect(requestSchemas.deleteSession.safeParse({}).success).toBe(false);
});
it('rejects malformed IDs', () => expect(requestSchemas.focusSession.safeParse({sessionId:'1'}).success).toBe(false));
it.each(['relative','\\\\server\\folder','\\\\?\\C:\\folder','C:\\x\u0000','shell:desktop'])('rejects unsafe path %s', value => expect(pathSchema.safeParse(value).success).toBe(false));
it('treats shell punctuation as path data', () => expect(pathSchema.safeParse("C:\\space 雪\\a'&;%[x]").success).toBe(true));
it('bounds session pages and inactivity settings, and upgrades saved settings', () => {
  const { sessionSettleHours, sessionDeleteHours, ...legacy } = defaultSettings;
  expect([sessionSettleHours, sessionDeleteHours, defaultSettings.historyPageSize]).toEqual([24, 720, 10]);
  expect(settingsSchema.parse(legacy)).toMatchObject({ sessionSettleHours: 24, sessionDeleteHours: 720 });
  for (const historyPageSize of [0, 101, 1.5]) expect(settingsSchema.safeParse({ ...defaultSettings, historyPageSize }).success).toBe(false);
  for (const field of ['sessionSettleHours', 'sessionDeleteHours']) {
    for (const value of [0, -1, 87601, Infinity, NaN]) expect(settingsSchema.safeParse({ ...defaultSettings, [field]: value }).success).toBe(false);
    expect(settingsSchema.safeParse({ ...defaultSettings, [field]: 48 }).success).toBe(true);
  }
  expect(requestEnvelopeSchema.safeParse({version:1,method:'getHistory',payload:{}}).success).toBe(false);
});
it('defaults automatic updates on for existing settings and preserves an explicit opt-out', () => {
  const { autoUpdate, ...legacy } = defaultSettings;
  expect(autoUpdate).toBe(true);
  expect(settingsSchema.parse(legacy).autoUpdate).toBe(true);
  expect(settingsSchema.parse({ ...legacy, autoUpdate: false }).autoUpdate).toBe(false);
  expect(settingsSchema.safeParse({ ...legacy, autoUpdate: 'false' }).success).toBe(false);
});
it('validates accents and structured process rules', () => {
  expect(settingsSchema.safeParse(defaultSettings).success).toBe(true);
  expect(settingsSchema.safeParse({...defaultSettings,accentColor:'pink'}).success).toBe(false);
  expect(settingsSchema.safeParse({...defaultSettings,processRules:[{...defaultSettings.processRules[0],executableBasenames:[],executablePaths:[]}]}).success).toBe(false);
  expect(settingsSchema.safeParse({...defaultSettings,processRules:[{...defaultSettings.processRules[0],regex:'.*'}]}).success).toBe(false);
});
it('loads settings saved before backgroundColor existed with the default background', () => {
  const { backgroundColor, ...legacy } = defaultSettings;
  const parsed = settingsSchema.safeParse(legacy);
  expect(backgroundColor).toBe('#111016');
  expect(parsed.success && parsed.data.backgroundColor).toBe('#111016');
  // Same path as Repository.settings(): JSON.parse of the stored row, then settingsSchema.parse.
  expect(settingsSchema.parse(JSON.parse(JSON.stringify(legacy))).backgroundColor).toBe('#111016');
  expect(settingsSchema.parse({ ...legacy, backgroundColor: '#ffffff' }).backgroundColor).toBe('#ffffff');
  expect(settingsSchema.safeParse({ ...defaultSettings, backgroundColor: 'white' }).success).toBe(false);
  expect(settingsSchema.safeParse({ ...defaultSettings, backgroundColor: '#fff' }).success).toBe(false);
});
it.each(['..\\agent\\cli.js','agent/../cli.js','agent/./cli.js','.','..','   '])('rejects native-invalid script suffix %s', suffix => {
  expect(settingsSchema.safeParse({...defaultSettings,processRules:[{...defaultSettings.processRules[0],scriptPathSuffixes:[suffix]}]}).success).toBe(false);
});
it('accepts path-component suffixes with either separator and dot-prefixed package names', () => {
  expect(settingsSchema.safeParse({...defaultSettings,processRules:[{...defaultSettings.processRules[0],scriptPathSuffixes:['agent/cli.js','agent\\cli.js','.agent/cli.js']}]}).success).toBe(true);
});
it('rejects whitespace-only executable basenames', () => {
  expect(settingsSchema.safeParse({...defaultSettings,processRules:[{...defaultSettings.processRules[0],executableBasenames:['  ']}]}).success).toBe(false);
});
it('rejects oversized observations and unknown fields', () => {
  expect(nativeEventSchema.safeParse({type:'observations',items:new Array(1001).fill({})}).success).toBe(false);
  expect(nativeEventSchema.safeParse({type:'unavailable',error:{code:'NATIVE_UNAVAILABLE',message:'Failed',retryable:true},token:'secret'}).success).toBe(false);
});
