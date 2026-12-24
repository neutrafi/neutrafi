import { readFileSync, readdirSync } from 'node:fs'
import { join, relative, resolve } from 'node:path'
import ts from 'typescript'
import { describe, expect, it } from 'vitest'

/**
 * Checks that each Tauri window is granted exactly the app commands its UI
 * can call (rust/apps/desktop/capabilities/*.json), that the main window keeps
 * every registered command, and that every registered command is in the app
 * manifest (build.rs). Without a manifest entry Tauri would refuse the command
 * in every window.
 *
 * How it works: the TypeScript checker starts at each window's root
 * declarations and follows each identifier to its declaration, so `api.foo`
 * pulls in `foo` only. A call is a command call when its callee is Tauri's
 * `invoke`, or a function that forwards its first parameter to one (such as
 * `call` in lib/api.ts). Its first argument must be a string literal; a
 * forwarded parameter is traced at the caller.
 *
 * Limits: a command name built at runtime is reported as a problem, not
 * traced. Module top-level side effects are covered only by the roots listed
 * below, so a new side effect in main.tsx needs a new root. Events are not
 * checked per window. A Tauri plugin package a window reaches must have a
 * matching permission in that window's capability (see PLUGIN_PERMISSION_PREFIX).
 */

const UI_ROOT = resolve(import.meta.dirname, '..', '..')
const SRC_ROOT = join(UI_ROOT, 'src')
/** The browser mock, which never runs in the desktop. */
const MOCK_ROOT = join(SRC_ROOT, 'lib', 'mock')
const DESKTOP_ROOT = resolve(UI_ROOT, '..', 'apps', 'desktop')

type Root = readonly [file: string, exportName: string]

/** Shared by every window: main.tsx runs these before it renders. */
const BOOT_ROOTS: Root[] = [
  ['src/components/AppearanceProvider.tsx', 'applyStoredAppearance'],
  ['src/components/AppearanceProvider.tsx', 'AppearanceProvider'],
  ['src/lib/theme.ts', 'applyGlass'],
  ['src/lib/uiErrors.ts', 'installUiErrorHandlers'],
  ['src/components/UiErrorBoundary.tsx', 'UiErrorBoundary'],
]

/**
 * Window label → the component its webview renders (main.tsx, App.tsx).
 * An `exact` window must be granted exactly what it reaches; the main window
 * must reach a subset of its grants, and it is granted every command.
 */
const WINDOWS: Record<string, { roots: Root[]; exact: boolean }> = {
  main: { roots: [['src/App.tsx', 'default'], ...BOOT_ROOTS], exact: false },
  osd: { roots: [['src/osd/OsdView.tsx', 'OsdView'], ...BOOT_ROOTS], exact: true },
  popover: { roots: [['src/pages/PopoverPage.tsx', 'PopoverPage'], ...BOOT_ROOTS], exact: true },
}

/** Tauri plugin packages the UI imports, and the permission prefix each needs. */
const PLUGIN_PERMISSION_PREFIX: Record<string, string> = {
  '@tauri-apps/plugin-dialog': 'dialog:',
}

interface Reach {
  /** Command name → call sites (file:line). */
  commands: Map<string, Set<string>>
  problems: string[]
  /** `@tauri-apps/*` packages the reachable code imports, other than the core API. */
  packages: Set<string>
}

const program = (() => {
  const configFile = ts.readConfigFile(join(UI_ROOT, 'tsconfig.json'), ts.sys.readFile)
  const parsed = ts.parseJsonConfigFileContent(configFile.config, ts.sys, UI_ROOT)
  return ts.createProgram({
    rootNames: Object.values(WINDOWS).flatMap((window) =>
      window.roots.map(([file]) => join(UI_ROOT, file)),
    ),
    options: parsed.options,
  })
})()
const checker = program.getTypeChecker()

/** Declarations a name refers to, following imports to their source. */
function declarationsOf(node: ts.Node): ts.Node[] {
  let symbol = checker.getSymbolAtLocation(node)
  if (symbol && symbol.flags & ts.SymbolFlags.Alias) symbol = checker.getAliasedSymbol(symbol)
  return symbol?.declarations ?? []
}

function packageOf(file: string): string | undefined {
  return /node_modules\/(@[^/]+\/[^/]+|[^/]+)\//.exec(file)?.[1]
}

/**
 * Tauri's own `invoke`, from @tauri-apps/api/core, or the `invoke` of the UI's
 * Transport interface, which the desktop build routes to it.
 */
function isBaseInvoke(decl: ts.Node): boolean {
  const file = decl.getSourceFile().fileName
  if (/node_modules\/@tauri-apps\/api\/core\./.test(file)) return true
  return (
    file === join(SRC_ROOT, 'lib/transport.ts') &&
    ts.isMethodSignature(decl) &&
    decl.name.getText() === 'invoke'
  )
}

function functionOf(decl: ts.Node): ts.FunctionLikeDeclaration | undefined {
  if (ts.isFunctionDeclaration(decl) || ts.isMethodDeclaration(decl)) return decl
  if (
    ts.isVariableDeclaration(decl) &&
    decl.initializer &&
    (ts.isArrowFunction(decl.initializer) || ts.isFunctionExpression(decl.initializer))
  ) {
    return decl.initializer
  }
  return undefined
}

const forwarderCache = new Map<ts.Node, boolean>()

/** A function that passes its first parameter as the command name of an invoke. */
function isForwarder(decl: ts.Node): boolean {
  const cached = forwarderCache.get(decl)
  if (cached !== undefined) return cached
  forwarderCache.set(decl, false) // a recursive call does not count by itself
  const fn = functionOf(decl)
  const first = fn?.parameters[0]
  let found = false
  if (fn?.body && first && ts.isIdentifier(first.name)) {
    const name = first.name.text
    const visit = (node: ts.Node): void => {
      if (found) return
      const arg = ts.isCallExpression(node) ? node.arguments[0] : undefined
      if (
        ts.isCallExpression(node) &&
        arg !== undefined &&
        ts.isIdentifier(arg) &&
        arg.text === name &&
        isInvokeCallee(node.expression)
      ) {
        found = true
        return
      }
      ts.forEachChild(node, visit)
    }
    visit(fn.body)
  }
  forwarderCache.set(decl, found)
  return found
}

function isInvokeCallee(expression: ts.Expression): boolean {
  const name = ts.isPropertyAccessExpression(expression) ? expression.name : expression
  if (!ts.isIdentifier(name)) return false
  return declarationsOf(name).some((decl) => isBaseInvoke(decl) || isForwarder(decl))
}

function reach(roots: readonly Root[]): Reach {
  const seen = new Set<ts.Node>()
  const pending: ts.Node[] = []
  const commands = new Map<string, Set<string>>()
  const problems: string[] = []
  const packages = new Set<string>()

  const enqueue = (node: ts.Node) => {
    if (seen.has(node)) return
    seen.add(node)
    pending.push(node)
  }
  const where = (node: ts.Node) => {
    const file = node.getSourceFile()
    const { line } = file.getLineAndCharacterOfPosition(node.getStart())
    return `${relative(UI_ROOT, file.fileName)}:${line + 1}`
  }
  const followIdentifier = (id: ts.Identifier) => {
    for (const decl of declarationsOf(id)) {
      const file = decl.getSourceFile().fileName
      const pkg = packageOf(file)
      if (pkg) {
        if (pkg.startsWith('@tauri-apps/') && pkg !== '@tauri-apps/api') packages.add(pkg)
      } else if (
        file.startsWith(SRC_ROOT) &&
        !file.startsWith(MOCK_ROOT + '/') &&
        !ts.isSourceFile(decl)
      ) {
        // A namespace import (`api`) names its whole module; its members are
        // followed where they are used (`api.profileList`), not all at once.
        enqueue(decl)
      }
    }
  }
  const scan = (node: ts.Node): void => {
    if (ts.isIdentifier(node)) followIdentifier(node)
    if (ts.isCallExpression(node) && isInvokeCallee(node.expression)) {
      const [first] = node.arguments
      if (first && (ts.isStringLiteral(first) || ts.isNoSubstitutionTemplateLiteral(first))) {
        const sites = commands.get(first.text) ?? new Set<string>()
        sites.add(where(node))
        commands.set(first.text, sites)
      } else if (!(first && ts.isIdentifier(first) && declarationsOf(first).some(ts.isParameter))) {
        problems.push(`${where(node)}: invoke needs a literal command name`)
      }
    }
    ts.forEachChild(node, (child) => {
      scan(child)
    })
  }

  for (const [file, name] of roots) {
    const sf = program.getSourceFile(join(UI_ROOT, file))
    const moduleSymbol = sf && checker.getSymbolAtLocation(sf)
    const exported = moduleSymbol ? checker.getExportsOfModule(moduleSymbol) : []
    const symbol = exported.find((s) => s.name === name)
    if (!symbol) throw new Error(`${file} does not export ${name}`)
    const target = symbol.flags & ts.SymbolFlags.Alias ? checker.getAliasedSymbol(symbol) : symbol
    for (const decl of target.declarations ?? []) enqueue(decl)
  }
  while (pending.length > 0) scan(pending.pop() as ts.Node)
  return { commands, problems, packages }
}

const reached = Object.fromEntries(
  Object.entries(WINDOWS).map(([label, window]) => [label, reach(window.roots)]),
) as Record<string, Reach>

interface Capability {
  windows: string[]
  permissions: (string | { identifier: string })[]
}

const capabilities: Capability[] = readdirSync(join(DESKTOP_ROOT, 'capabilities'))
  .filter((file) => file.endsWith('.json'))
  .map(
    (file) =>
      JSON.parse(readFileSync(join(DESKTOP_ROOT, 'capabilities', file), 'utf8')) as Capability,
  )

function permissionsOf(label: string): string[] {
  return capabilities
    .filter((capability) => capability.windows.includes(label))
    .flatMap((capability) => capability.permissions)
    .map((permission) => (typeof permission === 'string' ? permission : permission.identifier))
}

/** Commands a window may call: its `allow-<command>` app permissions. */
function granted(label: string): string[] {
  return permissionsOf(label)
    .filter((identifier) => identifier.startsWith('allow-'))
    .map((identifier) => identifier.slice('allow-'.length).replaceAll('-', '_'))
    .sort()
}

/** Every command in `generate_handler!` in main.rs, last path segment. */
function registeredCommands(): string[] {
  const source = readFileSync(join(DESKTOP_ROOT, 'src', 'main.rs'), 'utf8')
  const block = /generate_handler!\[([\s\S]*?)\]\)/.exec(source)?.[1]
  if (!block) throw new Error('generate_handler! not found in main.rs')
  return block
    .split('\n')
    .map((line) => line.replace(/\/\/.*$/, '').trim())
    .filter((line) => line !== '' && !line.startsWith('#['))
    .map((line) => (line.split('::').pop() ?? '').replace(/,$/, '').trim())
    .filter((name) => name !== '')
}

/** The names passed to `AppManifest::commands` (APP_COMMANDS in build.rs). */
function manifestCommands(): string[] {
  const build = readFileSync(join(DESKTOP_ROOT, 'build.rs'), 'utf8')
  const body = /const APP_COMMANDS: &\[&str\] = &\[([\s\S]*?)\];/.exec(build)?.[1]
  if (!body) throw new Error('APP_COMMANDS not found in build.rs')
  return [...body.matchAll(/"([a-z0-9_]+)"/g)].map((match) => match[1] ?? '')
}

const handlers = registeredCommands()

describe('app commands per window', () => {
  it('the app manifest lists exactly the registered commands', () => {
    const manifest = manifestCommands()
    expect(manifest.length).toBe(new Set(manifest).size)
    expect({
      notInManifest: handlers.filter((name) => !manifest.includes(name)),
      notRegistered: manifest.filter((name) => !handlers.includes(name)),
    }).toEqual({ notInManifest: [], notRegistered: [] })
  })

  it('the main window keeps every registered command', () => {
    expect(handlers.filter((name) => !granted('main').includes(name))).toEqual([])
  })

  for (const [label, window] of Object.entries(WINDOWS)) {
    it(`${label}: is granted exactly the commands its UI reaches`, () => {
      const { commands, problems, packages } = reached[label] ?? {
        commands: new Map<string, Set<string>>(),
        problems: [],
        packages: new Set<string>(),
      }
      const calls = [...commands.keys()].sort()
      const grants = granted(label)

      expect(problems).toEqual([])
      // Guards against an empty walk: each window must reach a command it certainly uses.
      expect(calls).toContain(
        { main: 'profile_list', osd: 'volume_get', popover: 'tray_popover_hide' }[label],
      )
      expect(calls.filter((name) => !handlers.includes(name))).toEqual([])
      expect({
        missing: calls.filter((name) => !grants.includes(name)),
        extra: window.exact ? grants.filter((name) => !calls.includes(name)) : [],
      }).toEqual({ missing: [], extra: [] })
      expect(
        [...packages].filter(
          (pkg) =>
            !permissionsOf(label).some((permission) =>
              permission.startsWith(PLUGIN_PERMISSION_PREFIX[pkg] ?? '\u0000'),
            ),
        ),
      ).toEqual([])
    })
  }

  it('the page of the main window gets dropped files', () => {
    const { app } = JSON.parse(readFileSync(join(DESKTOP_ROOT, 'tauri.conf.json'), 'utf8')) as {
      app: { windows: { label: string; dragDropEnabled?: boolean }[] }
    }
    // Tauri's own handler is on by default and keeps the drop event from the page.
    expect(app.windows.find(({ label }) => label === 'main')?.dragDropEnabled).toBe(false)
  })
})
