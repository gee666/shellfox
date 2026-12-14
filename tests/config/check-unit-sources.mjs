// Static only: read/parse source, never import Vitest config, fixtures or application code.
import { readFileSync, readdirSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import ts from 'typescript';

const project = fileURLToPath(new URL('../..', import.meta.url));
const read = file => readFileSync(path.join(project, file), 'utf8');
const guardTest = 'tests/unit/app-process-boundary.test.ts';
const browserTests = [
  'mobile/src/file-image-preview.browser.test.ts',
  'mobile/src/file-preview.browser.test.ts',
  'mobile/src/file-source-preview.browser.test.ts',
  'mobile/src/shared/image-editor.browser.test.ts',
];
const unitRoots = ['tests/unit', 'mobile/src'];
const unitInclude = ['tests/unit/**/*.test.ts', 'mobile/src/**/*.test.{ts,tsx}'];
const heldSuffix = /\.(?:e2e|os)\.test\.tsx?$/;
const processObject = /^(?:process|global(?:This)?\.process)$/;
const processEffects = new Set(['kill', 'getBuiltinModule', 'binding', 'dlopen', 'exit', 'abort']);
const protectedBuiltin = /^(?:node:)?(?:child_process|module|process|worker_threads|cluster)$/;
const launchModule = /^(?:node-pty|electron|esbuild|playwright(?:-core)?|@playwright\/test|puppeteer(?:-core)?)$/;
const heldFixture = /\.(?:native|safety)-fixture(?:\.ts)?$/;
const fixtureModule = /(?:test-fixtures?|\.assertions)\.tsx?$|^tests\/(?:fixtures|unit)\//;

function parse(file, source = read(file)) {
  const ast = ts.createSourceFile(file, source, ts.ScriptTarget.Latest, true);
  if (ast.parseDiagnostics.length) throw new Error(`Cannot parse ${file}`);
  return ast;
}
function walk(node, visit) { visit(node); ts.forEachChild(node, child => walk(child, visit)); }
function literal(node) { return node && ts.isStringLiteralLike(node) ? node.text : undefined; }
function property(node) {
  if (ts.isPropertyAccessExpression(node)) return node.name.text;
  if (ts.isElementAccessExpression(node)) return literal(node.argumentExpression);
}
function reference(file, specifier) {
  if (specifier.startsWith('.')) return path.posix.normalize(path.posix.join(path.posix.dirname(file), specifier));
  return specifier;
}
function builtin(specifier, name) { return specifier === name || specifier === `node:${name}`; }
function shadowsProcess(node) {
  const namedProcess = binding => ts.isIdentifier(binding.name) && binding.name.text === 'process';
  for (let scope = node.parent; scope; scope = scope.parent) {
    if (ts.isFunctionLike(scope) && scope.parameters.some(namedProcess)) return true;
    if (ts.isForOfStatement(scope) && ts.isVariableDeclarationList(scope.initializer) && scope.initializer.declarations.some(namedProcess)) return true;
  }
  return false;
}

export function inspectUnitSource(file, source) {
  const ast = parse(file, source), problems = [], dependencies = new Set(), localActorMocks = new Set();
  const report = (node, reason) => problems.push(`${file}:${ast.getLineAndCharacterOfPosition(node.getStart(ast)).line + 1}: ${reason}`);
  const check = (node, specifier, { typeOnly = false, dynamic = false } = {}) => {
    if (typeOnly) return;
    if (!specifier) return report(node, 'dynamic module specifier needs review');
    const target = reference(file, specifier);
    if (browserTests.some(held => held === target || held.replace(/\.tsx?$/, '') === target) ||
      heldSuffix.test(target + (target.endsWith('.test') ? '.ts' : '')) || heldFixture.test(target)) {
      report(node, `held test or actor fixture: ${specifier}`);
    }
    const browserImport = specifier === '@playwright/test' && browserTests.includes(file) && ts.isImportDeclaration(node);
    if (launchModule.test(specifier) && !browserImport) report(node, `direct actor/tool import: ${specifier}`);
    if (protectedBuiltin.test(specifier) && file !== guardTest &&
      (dynamic || !builtin(specifier, 'child_process') || !localActorMocks.has(specifier))) {
      report(node, `unreviewed process or loader import: ${specifier}`);
    }
    if (specifier.startsWith('.')) dependencies.add(target);
  };
  walk(ast, node => {
    if (!ts.isCallExpression(node) || node.expression.getText(ast) !== 'vi.mock') return;
    const specifier = literal(node.arguments[0]);
    if (!specifier || (!protectedBuiltin.test(specifier) && !launchModule.test(specifier))) return;
    const factory = node.arguments[1];
    if (!builtin(specifier, 'child_process') || !factory ||
      !(ts.isArrowFunction(factory) || ts.isFunctionExpression(factory)) || factory.parameters.length) {
      report(node, 'process builtin mock must be a local fake without importOriginal');
      return;
    }
    localActorMocks.add(specifier);
  });
  walk(ast, node => {
    if (ts.isImportDeclaration(node) || (ts.isExportDeclaration(node) && node.moduleSpecifier)) {
      const clause = ts.isImportDeclaration(node) ? node.importClause : undefined;
      const typeOnly = ts.isExportDeclaration(node) ? node.isTypeOnly : clause?.isTypeOnly ||
        (!clause?.name && clause?.namedBindings && ts.isNamedImports(clause.namedBindings) &&
          clause.namedBindings.elements.length > 0 && clause.namedBindings.elements.every(item => item.isTypeOnly));
      check(node, literal(node.moduleSpecifier), { typeOnly });
    }
    if ((ts.isPropertyAccessExpression(node) || ts.isElementAccessExpression(node)) &&
      processObject.test(node.expression.getText(ast)) && processEffects.has(property(node)) &&
      !(node.expression.getText(ast) === 'process' && shadowsProcess(node))) {
      report(node, 'global process kill/probe or builtin-loader escape');
    }
    if (ts.isVariableDeclaration(node) && ts.isObjectBindingPattern(node.name) && node.initializer &&
      processObject.test(node.initializer.getText(ast)) && !shadowsProcess(node) &&
      node.name.elements.some(element => processEffects.has((element.propertyName ?? element.name).getText(ast)))) {
      report(node, 'destructured process effect');
    }
    if (!ts.isCallExpression(node)) return;
    const call = node.expression.getText(ast), args = node.arguments;
    if (node.expression.kind === ts.SyntaxKind.ImportKeyword) check(node, literal(args[0]), { dynamic: true });
    if (call === 'require' || call === 'module.require' || (call === 'createRequire' && file !== guardTest)) report(node, 'CJS escape');
    if (['vi.importActual', 'vi.unmock', 'vi.doUnmock'].includes(call)) {
      const specifier = literal(args[0]);
      if (!specifier || protectedBuiltin.test(specifier) || launchModule.test(specifier)) report(node, 'actual actor passthrough');
      else check(node, specifier);
    }
    if (call === 'vi.doMock' && protectedBuiltin.test(literal(args[0]) ?? '')) report(node, 'late process mock');
  });
  return { problems, dependencies: [...dependencies] };
}
function files(dir) {
  return readdirSync(path.join(project, dir), { withFileTypes: true }).flatMap(entry => {
    const file = `${dir}/${entry.name}`;
    return entry.isDirectory() ? files(file) : [file];
  });
}
function checkList(actual, expected, message) {
  if (JSON.stringify(actual) !== JSON.stringify(expected)) throw new Error(message);
}

export function selection() {
  const candidates = unitRoots.flatMap(root => files(root).filter(file => (root === 'tests/unit' ? /\.test\.ts$/ : /\.test\.tsx?$/).test(file))).sort();
  for (const file of candidates) if (heldSuffix.test(file)) throw new Error(`Native test in unit roots: ${file}`);
  for (const file of browserTests) if (!candidates.includes(file)) throw new Error(`Browser test missing: ${file}`);
  const config = parse('vitest.config.ts');
  let testOptions;
  walk(config, node => {
    if (ts.isPropertyAssignment(node) && node.name.getText(config) === 'test' && ts.isObjectLiteralExpression(node.initializer)) testOptions = node.initializer;
  });
  function option(name) {
    const value = testOptions?.properties.find(node => ts.isPropertyAssignment(node) && node.name.getText(config) === name)?.initializer;
    if (!value || !ts.isArrayLiteralExpression(value)) throw new Error(`Missing explicit Vitest ${name}`);
    return value.elements;
  }
  checkList(option('include').map(literal), unitInclude, 'Unit include changed; re-review source selection');
  checkList(option('setupFiles').map(literal), ['tests/unit/setup-app-boundary.ts'], 'Unit config lost its boundary setup');
  return candidates;
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const unit = selection();
  const knownSources = new Set(unitRoots.flatMap(files).concat(files('tests/fixtures')));
  const queue = [...unit], scanned = new Set(), failures = [];
  for (const file of queue) {
    if (scanned.has(file)) continue;
    scanned.add(file);
    const result = inspectUnitSource(file, read(file));
    failures.push(...result.problems);
    for (const dependency of result.dependencies) {
      const source = [dependency, `${dependency}.ts`, `${dependency}.tsx`].find(name => knownSources.has(name) && fixtureModule.test(name));
      if (source) queue.push(source);
    }
  }
  if (failures.length) throw new Error(failures.join('\n'));
  console.log(`Static selection: ${unit.length} unit files, including ${browserTests.length} browser tests; ${scanned.size} unit test/fixture sources checked`);
}
