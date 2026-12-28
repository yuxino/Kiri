import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';

const read = file => readFileSync(new URL(file, import.meta.url), 'utf8');
const { bundle: {windows: {nsis}} } = JSON.parse(read('../tauri.windows.conf.json'));
const source = read('installer.nsi').replaceAll('\r\n', '\n').replace(/^\s*;.*$/gm, '');
const section = name => source.split('Section ' + name + '\n')[1].split('SectionEnd')[0];
const expandRuntime = body => body.replace(/!insertmacro (KiriReadRuntime|KiriRuntimeMissing)/g,
  (_, name) => source.split('!macro ' + name + '\n')[1].split('!macroend')[0].trim());

test('Kiri uses the local template with the shared theme and the existing user scope', () => {
  assert.equal(nsis.template, 'windows/installer.nsi');
  assert.equal(nsis.installerHooks, 'installer-theme/generated/theme.nsh');
  assert.equal(nsis.installMode ?? 'currentUser', 'currentUser');
  assert.equal(nsis.displayLanguageSelector, false);
  assert.ok(source.includes('!include "{{installer_hooks}}"'));
  assert.ok(source.includes('!insertmacro MUI_LANGUAGE "{{this}}"'));
});

test('reject running instances before setup, writes and uninstall without forced termination', () => {
  assert.doesNotMatch(source, /CheckIfAppIsRunning|KillProcess|taskkill/i);
  for (const name of ['EarlyChecks', 'Install', 'Uninstall']) {
    assert.ok(section(name).trimStart().startsWith('!insertmacro KiriRequireClosed'));
  }
  const guard = source.split('!macro KiriRequireClosed')[1].split('!macroend')[0];
  assert.match(guard, /::FindProcessCurrentUser.*\n\s+Pop \$R0/);
  assert.match(guard, /SetErrorLevel 32\s+Quit/);
  assert.ok(source.indexOf('Section WebView2') < source.indexOf('Section Install\n'));
  const page = source.split('Function PageLeaveReinstall')[1].split('FunctionEnd')[0];
  assert.match(page, /\$UpdateMode = 1\s+\$\{OrIf\} \$PassiveMode = 1\s+\$\{OrIf\} \$\{Silent\}\s+Goto reinst_done/);
  assert.match(section('Uninstall'), /Delete .*MAINBINARYNAME.*\s+\$\{If\} \$\{FileExists\} .*\s+SetErrorLevel 32\s+Quit/);
});

test('interactive upgrades and WiX migrations must guard legacy uninstall before EarlyChecks', () => {
  const page = source.split('Function PageLeaveReinstall')[1].split('FunctionEnd')[0];
  assert.equal(page.match(/ExecWait /g)?.length, 1);
  assert.match(page, /reinst_uninstall:\s+!insertmacro KiriRequireClosed\s+[\s\S]*?SetErrorLevel 1603\s+Quit[\s\S]*?!insertmacro KiriReadRuntime[\s\S]*?ExecWait/);
  assert.match(page, /ClearErrors\s+ExecWait '\$R1' \$0\s+\$\{If\} \$\{Errors\}\s+StrCpy \$0 1603/);
  assert.match(page, /\$0 = 1602\s+\$\{OrIf\} \$0 = 1\s+SetErrorLevel 1602\s+Quit/);
  assert.match(page, /\$0 <> 0\s+MessageBox[\s\S]*SetErrorLevel 1603\s+Quit/);
});

test('legacy removal checks the old path and WiX registration independently of the new /D', () => {
  const page = source.split('Function PageLeaveReinstall')[1].split('FunctionEnd')[0];
  const [prepare, verify] = page.split('ExecWait');
  assert.match(prepare, /ReadRegStr \$4 SHCTX .*MANUPRODUCTKEY[\s\S]*"MainBinaryName"[\s\S]*StrCpy \$KiriPreviousExe "\$4\\\$R3"/);
  assert.match(prepare, /HKLM "\$KiriPreviousWixKey" "InstallLocation"[\s\S]*StrCpy \$KiriPreviousExe "\$4\\\$\{MAINBINARYNAME\}\.exe"/);
  assert.match(verify, /HKLM "\$KiriPreviousWixKey" "UninstallString"[\s\S]*StrCpy \$0 1603/);
  assert.match(verify, /\$\{FileExists\} "\$KiriPreviousExe"\s+StrCpy \$0 1603/);
  assert.doesNotMatch(verify, /\$INSTDIR/);
});

test('absent WebView2 stops an update before installation, retaining first-install bootstrap', () => {
  const runtime = expandRuntime(section('WebView2'));
  assert.match(runtime, /HKLM[\s\S]*HKCU[\s\S]*0\.0\.0\.0[\s\S]*\$UpdateMode = 1\s+[\s\S]*?SetErrorLevel 1157\s+Quit\s+\$\{Else\}[\s\S]*NSISdl::download/);
  assert.match(runtime, /UninstallString"[\s\S]*DisplayVersion"[\s\S]*\$UpdateMode = 1[\s\S]*\$\{FileExists\} .*MAINBINARYNAME.*[\s\S]*SetErrorLevel 1157[\s\S]*NSISdl::download/);
  assert.match(runtime, /ExecWait .*\/install.*\s+\$\{If\} \$\{Errors\}[\s\S]*HKLM[\s\S]*HKCU[\s\S]*SetErrorLevel 1157\s+Quit[\s\S]*webview2InstallSuccess/);
});

test('ARP has distinct interactive and quiet commands, with /S outside the executable quotes', () => {
  const commands = section('Install').split('\n').filter(line => /^\s*WriteRegStr SHCTX .*UninstallString"/.test(line));
  assert.equal(commands.length, 2);
  const values = commands.map(line => {
    const pair = line.match(/"((?:Quiet)?UninstallString)" (.+)$/);
    return [pair[1], pair[2].slice(1, -1).replaceAll('$\\"', '"')];
  });
  const dir = 'C:\\Users\\Test User\\应用 空间\\kiri';
  const [normal, quiet] = values.map(([, value]) => value.replace('$INSTDIR', dir));
  assert.deepEqual(values.map(([key]) => key), ['UninstallString', 'QuietUninstallString']);
  assert.equal(normal, '"' + dir + '\\uninstall.exe"');
  assert.equal(quiet, normal + ' /S');
  assert.match(section('Install'), /WriteUninstaller .*\s+\$\{If\} \$\{Errors\}[\s\S]*SetErrorLevel 5\s+Quit/);
  assert.match(section('Install'), /ReadRegStr .*QuietUninstallString.*\s+StrCmpS .* \/S' kiri_quiet_verified\s+SetErrorLevel 5\s+Quit/);
});
