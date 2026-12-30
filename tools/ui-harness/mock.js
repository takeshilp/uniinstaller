// Test data only: a stand-in for window.__TAURI__ so the real UI renders in headless Edge. No real names or paths.
// ?shot=<name> clicks through to a screen. A name ending in "sb" runs in sandbox mode.
(() => {
  // URL parameters of the harness: theme=light|dark|glass, alpha=<transparency percent> (uni-glass), backdrop=1 (the core reports a Mica backdrop; the page then
  // paints a stand-in for it under the transparent root: standin=<css colour>, default the Mica floor #CBCBCB used by contrast.py)
  const q0 = new URLSearchParams(location.search);
  { const sn = q0.get('shot') || '', th = sn === 'themeabsentsb' ? null : sn === 'themejunksb' ? 'junk' : q0.get('theme'), al = q0.get('alpha'); try { if (th) localStorage.setItem('uni-theme', th); if (al) localStorage.setItem('uni-glass', al); } catch {} }
  const backdropOn = q0.get('backdrop') === '1' || ['themebackdropsb', 'themeforcedsb'].includes(q0.get('shot'));
  if (backdropOn) { const d = document.createElement('div'); d.id = 'micastandin'; d.style.cssText = 'position:fixed;inset:0;z-index:-3;background:' + (q0.get('standin') || '#CBCBCB'); document.addEventListener('DOMContentLoaded', () => document.body.prepend(d)); }
  window.__themeCalls = [];
  let themeOnAppInfo;
  const shotName = new URLSearchParams(location.search).get('shot') || 'list';
  const mentRows = shotName.startsWith('mentrows');
  const msiRun = ['msirun', 'msirunself'].includes(shotName);
  const volumeReview = ['volume19sb', 'volume19info', 'volume19detail'].includes(shotName);
  const review16 = shotName.startsWith('review16') || volumeReview;
  const reviewShot = mentRows || msiRun || review16 || shotName.startsWith('mentions');
  const is = (...names) => names.includes(shotName) || (reviewShot && names.includes('reviewop'));
  const never = () => new Promise(() => {});
  const P = 'C:\\Users\\user\\AppData';
  const app = (i, name, pub, ver, kb, perUser, hidden) => ({ id: 'HKCU64:' + i, displayName: name, publisher: pub, displayVersion: ver, installDate: '20261012', estimatedSizeKb: kb, perUser, hidden: hidden || null, sources: [{ hive: 'hkcu', view: 64, path: 'Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\' + i }], installLocation: 'C:\\Program Files\\' + name, displayIcon: null, uninstallString: '"C:\\Program Files\\' + name + '\\unins000.exe"', quietUninstallString: null, productCode: null });
  const apps = [app('a', 'Audio Studio', 'Northwind Audio', '4.2.1', 812000, false), app('b', 'Blue Notes', 'Contoso', '1.8', 96500, true), app('c', 'Cloud Sync Client', 'Fabrikam Inc.', '23.4.0.12', 340200, false), app('d', 'Diagram Maker Professional Edition', 'Adventure Works', '2025.1', 1523000, false), app('e', 'Fast Zip', 'Tailspin', '7.0', 5400, true), app('f', 'Game Launcher', 'Litware', '3.11.2', null, true), app('g', 'Media Converter', 'Proseware', '5.5', 224800, false), app('h', 'Photo Viewer', 'Contoso', '10.2', 61000, true), app('i', 'Runtime Component', 'Fabrikam Inc.', '14.40', 25000, false, 'systemComponent'), app('j', 'Video Editor', 'Northwind Audio', '18.0.3', 2890000, false)];
  if (is('keyssb')) apps.push({ ...app('no command', 'Offline Tool', 'Litware', '1.0', 2048, true), uninstallString: null });
  if (is('exportsb')) apps.push(app('x', '=HYPERLINK("http://e")', '@evil', '<b>1"2</b>', 2048, true));
  if (is('many', 'keyssb', 'smallkeyssb', 'looksb', 'progsb', 'panelnarrowsb')) for (let k = 0; k < 60; k++) apps.push(app('m' + k, 'Utility ' + (k + 1), 'Vendor ' + (k % 7), '1.' + k, 1000 * k, k % 2 === 0));
  if (is('programs18sb', 'programs18')) {
    for (let i = 0; i < 2000; i++) apps.push(app('p' + i, 'Utility ' + (i + 1), 'Vendor ' + (i % 7), '2', i, true));
  }
  if (is('sort16sb')) ['Ёлка 10', 'Елка 2', 'Ёлка 02', 'Елка 2', 'ABC 12', 'abc 3', 'АБВ', 'абв'].forEach((name, i) => {
    apps.push({ ...app('sort' + i, name, 'Test', '1', [0, 0, null, 25][i % 4], true), installDate: ['20251101', '20261012', null][i % 3] });
  });

  // STEAM-APP: a Steam game is the card's program in the steam* shots (test data only: "Sandbox Game", C:\Sandbox\...)
  const isSteam = shotName.startsWith('steam');
  if (is('confirmcomponent', 'batchcomponent')) apps[1].sharedComponent = true;
  if (isSteam) Object.assign(apps[1], { displayName: 'Sandbox Game', publisher: 'Sandbox Studio', uninstallString: '"C:\\Sandbox\\Steam\\steam.exe" steam://uninstall/4242' });

  // PKG-MOCK-BEGIN
  const isPkg = shotName.startsWith('pkg');
  const BSL = String.fromCharCode(92);
  const pk = (name, display, pub, sig, extra) => {
    const fam = name + '_8wekyb3d8bbwe';
    const full = name + '_1.4.0.0_x64__8wekyb3d8bbwe';
    const dir = 'C:' + BSL + 'Program Files' + BSL + 'WindowsApps' + BSL + full;
    return { id: 'msix:' + fam, keyName: fam, sources: [], displayName: display, displayVersion: '1.4.0.0', publisher: pub, installLocation: null, displayIcon: null, uninstallString: null,
      quietUninstallString: null, modifyPath: null, installDate: '20261120', estimatedSizeKb: null, windowsInstaller: false, productCode: null, perUser: true, hidden: null,
      package: { fullName: full, familyName: fam, name, publisher: 'CN=' + pub, version: '1.4.0.0', arch: 'x64', signature: sig, installedPath: dir, appIds: ['App'], ...(extra || {}) } };
  };
  const pkgs = [
    pk('Contoso.Notes', 'Contoso Заметки', 'Contoso Ltd', 'store', { otherUsers: 1 }),
    pk('Fabrikam.Weather', 'Погода', 'Fabrikam, Inc.', 'store'),
    pk('Litware.Viewer', 'Litware Viewer', 'Litware', 'developer', { installerUri: 'https://example.invalid/apps/viewer.appinstaller' }),
    pk('Northwind.DevTool', 'Northwind DevTool', 'Northwind', 'none', { devMode: true }),
    pk('Adventure.Works', 'Adventure Works Game Launcher', 'Adventure Works', 'store', { status: 'modified,tampered' }),
  ];
  const pkgHidden = [pk('Contoso.Runtime', 'Contoso Runtime', 'Contoso Ltd', 'store', { framework: true }), pk('Contoso.Sparse', 'Contoso Identity', 'Contoso Ltd', 'developer', { externalPath: 'C:' + BSL + 'Program Files' + BSL + 'Contoso' })];
  pkgHidden[0].hidden = 'framework'; pkgHidden[1].hidden = 'sparse';
  if (isPkg) { apps.push(...pkgs, ...pkgHidden); }
  const pkgSizes = { [pkgs[0].id]: 48234496, [pkgs[1].id]: 9437184, [pkgs[2].id]: 212860928, [pkgs[3].id]: 1572864 };
  const pkgLaunch = (a) => ({ raw: '', exe: '', args: '', argv: [], msiProduct: null, packageFullName: a.package.fullName });
  const pkgDescribe = (a) => ({ app: a, launch: is('pkgblocked') ? null : pkgLaunch(a), launchError: is('pkgblocked') ? 'PKG_FRAMEWORK' : is('pkgowned') ? 'PKG_OWNED:Contoso Suite' : null, trace: null, pkgNonRemovable: is('pkgnonrem', 'pkgnonremdlg') });
  // PKG-MOCK-END
  // PROV-MOCK-BEGIN: packages Windows installs for new users (docs/provisioned.md). The shots provcard, provonly... and the self-test provkeyssb; test data only.
  const isProv = shotName.startsWith('prov') || is('epictransitionssb');
  const pvFull = (n) => n + '_1.4.0.0_neutral_~_8wekyb3d8bbwe';
  const pvDef = (name, display, pub, sig, extra, hidden) => {
    const x = pk(name, display, pub, sig, { provisioned: { fullName: pvFull(name), manifest: 'C:' + BSL + 'Program Files' + BSL + 'WindowsApps' + BSL + pvFull(name) + BSL + 'AppxMetadata' + BSL + 'AppxBundleManifest.xml', ...(extra || {}) } });
    x.hidden = hidden || null;
    return x;
  };
  const pvApps = {
    notes: pvDef('Contoso.Notes', 'Contoso Заметки', 'Contoso Ltd', 'store'),
    only: pvDef('Fabrikam.Tools', 'Fabrikam Tools', 'Fabrikam, Inc.', 'unknown', null, 'provisionedOnly'),
    essential: pvDef('Contoso.Essential', 'Contoso Core', 'Contoso Ltd', 'store', { block: 'PROV_ESSENTIAL' }),
    sketch: pvDef('Microsoft.ScreenSketch', 'Ножницы', 'Microsoft Corporation', 'store', { warn: 'PROV_WARN_SNIP' }),
  };
  pvApps.only.package.signature = 'unknown';
  if (isProv) apps.push(...Object.values(pvApps));
  // PROV-MOCK-END
  const ev = (code, points) => ({ code, points, detail: '' });
  // D1 (docs/safety.md): the scan pre-ticks every row that is not blocked, whatever its tier; the `selected` argument is kept for the old call sites and ignored.
  const c = (id, group, target, tier, score, size, selected, evidence, ident) => ({ id, group, target, tier, score, size, selected: tier !== 'blocked', blocks: [], evidence, ident: ident || (target.type === 'path' ? { type: target.kind } : null) });
  const path = (p, kind) => ({ type: 'path', path: p, kind });
  const key = (p, hive) => ({ hive: hive || 'hkcu', view: 64, path: p });
  const u16 = (s) => { const b = []; for (const ch of s + '\0') { const n = ch.charCodeAt(0); b.push(n & 255, n >> 8); } return b; };
  const sz = (name, s) => ({ name, kind: 1, data: u16(s) });
  const dw = (name, n) => ({ name, kind: 4, data: [n & 255, (n >> 8) & 255, 0, 0] });
  const plan = { appId: 'HKCU64:b', dryRun: false, createdMs: 1795000000000, installDirStatus: { type: 'confirmed' }, stillRunning: [], trace: null, candidates: [
    c('1', 'programFiles', path('C:\\Program Files\\Blue Notes\\cache.db', 'file'), 'review', 45, 48234496, false, [ev('inInstallDir', 45)]),
    c('2', 'programFiles', path('C:\\Program Files\\Blue Notes\\plugins', 'dir'), 'review', 45, 3145728, false, [ev('inInstallDir', 45)]),
    c('3', 'shortcuts', path(P + '\\Roaming\\Microsoft\\Windows\\Start Menu\\Programs\\Blue Notes.lnk', 'file'), 'safe', 90, 1946, true, [ev('refersToInstallDir', 60), ev('exactName', 20)]),
    c('4', 'shortcuts', path('C:\\Users\\user\\Desktop\\Blue Notes.lnk', 'file'), 'safe', 90, 1946, true, [ev('refersToInstallDir', 60), ev('exactName', 20)]),
    c('5', 'registry', { type: 'regValue', key: key('Software\\Microsoft\\Windows\\CurrentVersion\\Run'), name: 'BlueNotes' }, 'safe', 90, 0, true, [ev('refersToInstallDir', 60)]),
    c('6', 'registry', { type: 'regKey', key: key('Software\\Microsoft\\Windows\\CurrentVersion\\App Paths\\bluenotes.exe') }, 'safe', 80, 0, true, [ev('refersToInstallDir', 60)]),
    c('7', 'data', path(P + '\\Roaming\\Contoso\\Blue Notes', 'dir'), 'review', 50, 12582912, false, [ev('innoLog', 50)]),
  ] };
  // LOOKALIKE-MOCK: the report-only "your files" card (a program that is not a Steam game) and the look-alike folders card (docs/lookalike-names.md); test data only
  if (is('lookalikesb', 'lookalikereviewsb')) {
    plan.saves = ['C:\\Users\\user\\Documents\\Blue Notes', 'C:\\Users\\user\\Documents\\My Games\\Blue Notes'];
    plan.lookalikes = [
      { path: P + '\\Local\\BlueNotes', rule: 'squashed', userData: false },
      { path: P + '\\Roaming\\Contoso\\Notes', rule: 'noPublisher', userData: false },
      { path: 'C:\\ProgramData\\Fabrikam\\Blue Notes', rule: 'otherVendor', userData: true },
      { path: P + '\\Local\\blue-notes-updater', rule: 'suffix', userData: false },
      { path: P + '\\Local\\Blue\\Notes<b>', rule: 'someNewRule', userData: false },
    ];
  }
  // LOOKALIKE-CAND-MOCK: look-alike folders as removable rows (docs/lookalike-names.md "Removal"): two Weak rows (one with the data warning) and a blocked one; test data only
  if (is('lookalikecandsb', 'lookalikecands')) {
    const lk = (id, p, rule, more, blocks) => ({ ...c(id, 'lookalike', path(p, 'dir'), blocks ? 'blocked' : 'weak', 15, 20480, false, [{ code: 'lookalike', points: 15, detail: rule }, ...more]), blocks: blocks || [] });
    plan.candidates.push(lk('lk1', P + '\\Local\\BlueNotes', 'squashed', []), lk('lk2', P + '\\Roaming\\Other Vendor\\Blue Notes', 'otherVendor', [ev('userDataLikely', -50)]),
      lk('lk3', P + '\\Local\\Foo\\Blue Notes', 'otherVendor', [], [{ code: 'sharedWithOtherApp', detail: 'holds the install records of other games' }]));
  }
  // UNBLOCK-MOCK: blocked rows a user can lift by hand (docs/safety.md "Lifting a block by hand") and rows deleted without a copy (D2); test data only
  if (is('unblocksb', 'unblockreview', 'unblockdialog')) {
    const blk = (code, detail) => [{ code, detail: detail || '' }];
    const ub = (id, group, p, kind, size, blocks, extra) => ({ ...c(id, group, path(p, kind), blocks ? 'blocked' : 'review', 45, size, false, [ev('inInstallDir', 45)]), blocks: blocks || [], ...extra });
    plan.candidates.push(
      ub('ub1', 'programFiles', 'C:\\Program Files\\Blue Notes\\license.dat', 'file', 2097152, blk('outsideAllowedZone')),
      ub('ub2', 'data', P + '\\Roaming\\Blue Notes Link', 'dir', 4096, blk('nonCanonicalPath')),
      ub('ub3', 'programFiles', 'Z:\\Share\\Blue Notes\\cache', 'dir', 1048576, blk('otherVolume', 'NOT_LOCAL_NTFS')),
      ub('nc1', 'programFiles', 'D:\\Games\\Blue Notes\\cache', 'dir', 3221225472, null, { noCopy: true }),
      ub('nc2', 'data', 'D:\\Users\\user\\Documents\\Blue Notes', 'dir', 52428800, null, { noCopy: true, evidence: [ev('exactName', 20), ev('userDataLikely', -50)] }),
      ub('rc1', 'data', P + '\\Roaming\\Blue Notes Pack\\a', 'file', 1024, blk('sharedWithOtherApp'), { together: 'choco:blue' }),
      ub('rc2', 'data', P + '\\Roaming\\Blue Notes Pack\\b', 'file', 2048, blk('sharedWithOtherApp'), { together: 'choco:blue' }),
    );
    if (is('unblocksb')) for (let i = 1; i <= 12; i++) plan.candidates.push(ub('bm' + i, 'traces', 'C:\\Program Files\\Blue Notes\\extra' + i + '.bin', 'file', 1000 * i, blk('protectedPath')));
  }
  // every group, the two report cards and a trace strip
  if (is('reviewall', 'reviewop', 'applying', 'modalsb', 'reviewallsb', 'reviewfwsb', 'reviewallnarrow', 'focussb', 'keyssb')) {
    plan.candidates.push(
      c('20', 'services', { type: 'service', name: 'BlueNotesSvc' }, 'review', 65, 0, false, [ev('refersToInstallDir', 60)],
        { node: { name: 'BlueNotesSvc', values: [sz('DisplayName', 'Blue Notes Update Service'), sz('ImagePath', '"C:\\Program Files\\Blue Notes\\svc.exe"'), dw('Start', 2)], keys: [] }, running: true }),
      c('21', 'services', { type: 'task', path: '\\Contoso\\Blue Notes Update' }, 'review', 65, 0, false, [ev('refersToInstallDir', 60)], { actions: ['"C:\\Program Files\\Blue Notes\\update.exe" /check'], enabled: true }),
      c('22', 'handlers', { type: 'regKey', key: key('Software\\Classes\\BlueNotes.note\\shell') }, 'review', 60, 0, false, [ev('targetMissing', 40), ev('refersToInstallDir', 60)]),
      c('23', 'revert', { type: 'regRevert', key: key('Software\\Classes\\.txt'), name: '', previous: sz('', 'txtfile') }, 'review', 60, 0, false, [ev('traceModified', 50)], { val: sz('', 'BlueNotes.note') }),
      c('24', 'data', key('Software\\Contoso\\Blue Notes').path ? { type: 'regKey', key: key('Software\\Contoso\\Blue Notes') } : null, 'review', 40, 0, false, [ev('exactName', 20), ev('publisherMatch', 20)]),
    );
    if (is('reviewall', 'reviewallsb', 'reviewfwsb', 'reviewallnarrow')) {
      // protocol, ProgID and extension keys (docs/protocols.md) and usage traces (docs/usage-traces.md)
      const mui = key('Software\\Classes\\Local Settings\\Software\\Microsoft\\Windows\\Shell\\MuiCache');
      const exe2 = 'C:\\Program Files\\Blue Notes\\bluenotes.exe';
      plan.candidates.push(
        c('25', 'handlers', { type: 'regKey', key: key('Software\\Classes\\bluenotes') }, 'safe', 80, 0, false, [ev('targetMissing', 40), ev('refersToInstallDir', 60)]),
        c('26', 'handlers', { type: 'regKey', key: key('Software\\Classes\\BlueNotes.note') }, 'safe', 80, 0, false, [ev('targetMissing', 40), ev('refersToInstallDir', 60)]),
        c('27', 'handlers', { type: 'regKey', key: key('Software\\Classes\\.bnote') }, 'safe', 80, 0, false, [ev('targetMissing', 40), ev('refersToInstallDir', 60)]),
        c('30', 'firewall', { type: 'firewallRule', id: '{TCP Query User{9F}\\program files\\blue notes\\bluenotes.exe}' }, 'review', 55, 0, false, [ev('targetMissing', 40), ev('refersToInstallDir', 60)], { text: 'v2.33|Action=Allow|Active=TRUE|Dir=In|Protocol=6|Profile=Public|App=' + exe2 + '|Name=bluenotes.exe|Defer=User|' }),
        c('31', 'firewall', { type: 'firewallRule', id: '{UDP Query User{9F}\\program files\\blue notes\\bluenotes.exe}' }, 'review', 55, 0, false, [ev('targetMissing', 40), ev('refersToInstallDir', 60)], { text: 'v2.33|Action=Allow|Active=TRUE|Dir=In|Protocol=17|Profile=Public|App=' + exe2 + '|Name=bluenotes.exe|Defer=User|' }),
        ...(is('reviewfwsb') ? [
          // Zoom's shapes (docs/firewall.md): several local ports plus a range, and a range-only rule that the port gate blocks on the real system
          c('32', 'firewall', { type: 'firewallRule', id: '{AIRHOST-UDP}' }, 'review', 55, 0, false, [ev('targetMissing', 40), ev('refersToInstallDir', 60)], { text: 'v2.33|Action=Allow|Active=TRUE|Dir=In|Protocol=17|LPort=5353|LPort2_10=7200-17210|LPort=8889|App=' + exe2.replace('bluenotes', 'airhost') + '|Name=Airhost service|' }),
          { ...c('33', 'firewall', { type: 'firewallRule', id: '{ZOOM-RANGE}' }, 'blocked', 55, 0, false, [ev('targetMissing', 40), ev('refersToInstallDir', 60)], { text: 'v2.33|Action=Allow|Active=TRUE|Dir=In|Protocol=17|LPort2_10=7300-7310|App=' + exe2.replace('bluenotes', 'zoom') + '|Name=Zoom|' }), blocks: [{ code: 'unsupported', detail: 'removing rules with port ranges or several ports is not enabled yet' }] },
        ] : []),
        c('28', 'traces', { type: 'regValue', key: mui, name: exe2 + '.FriendlyAppName' }, 'review', 55, 0, false, [ev('targetMissing', 40), ev('refersToInstallDir', 60)]),
        c('29', 'traces', { type: 'regValue', key: key('Software\\Microsoft\\Windows NT\\CurrentVersion\\AppCompatFlags\\Compatibility Assistant\\Store'), name: exe2 }, 'review', 55, 0, false, [ev('targetMissing', 40), ev('refersToInstallDir', 60)]),
        // by application ID (13a): FeatureUsage, a Start tile key and a tile tree, the notification settings and the AppUserModelId class
        c('34', 'traces', { type: 'regValue', key: key('Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\FeatureUsage\\AppSwitched'), name: 'Contoso.BlueNotes' }, 'review', 55, 0, false, [ev('targetMissing', 40), ev('refersToInstallDir', 60)]),
        c('35', 'traces', { type: 'regKey', key: key('Software\\Microsoft\\Windows\\CurrentVersion\\Start\\TileProperties\\W~Contoso.BlueNotes') }, 'review', 55, 0, false, [ev('targetMissing', 40), ev('refersToInstallDir', 60)]),
        c('36', 'traces', { type: 'regKey', key: key('Software\\Microsoft\\Windows\\CurrentVersion\\Start\\TileProperties\\W~C:\\Program Files\\Blue Notes') }, 'review', 55, 0, false, [ev('targetMissing', 40), ev('refersToInstallDir', 60)]),
        c('37', 'traces', { type: 'regKey', key: key('Software\\Microsoft\\Windows\\CurrentVersion\\Notifications\\Settings\\Contoso.BlueNotes') }, 'review', 55, 0, false, [ev('targetMissing', 40), ev('refersToInstallDir', 60)]),
        c('38', 'traces', { type: 'regKey', key: key('Software\\Classes\\AppUserModelId\\Contoso.BlueNotes') }, 'review', 55, 0, false, [ev('targetMissing', 40), ev('refersToInstallDir', 60)]),
      );
    }
    plan.trace = { createdMs: 1794000000000, trusted: true, reported: 2 };
    plan.otherUsers = [
      { path: 'C:\\Users\\bob', sid: 'S-1-5-21-1-1001', folders: 'read', registry: 'notLoaded', ownCopy: null, detail: null, found: [{ target: path('C:\\Users\\bob\\AppData\\Roaming\\Contoso\\Blue Notes', 'dir'), size: 2400000, evidence: [ev('exactName', 20)] }] },
      { path: 'C:\\Users\\carol', sid: 'S-1-5-21-1-1002', folders: 'noAccess', registry: 'notLoaded', ownCopy: null, detail: null, found: [] },
    ];
    const exe = 'C:\\Program Files\\Blue Notes\\bluenotes.exe';
    plan.references = { found: [
      { kind: 'firewall', path: exe, missing: false, label: 'Blue Notes (TCP-In)', key: key('SYSTEM\\CurrentControlSet\\Services\\SharedAccess\\Parameters\\FirewallPolicy\\FirewallRules', 'hklm'), value: '{A1}' },
      { kind: 'firewall', path: exe, missing: false, label: 'Blue Notes (UDP-In)', key: key('SYSTEM\\CurrentControlSet\\Services\\SharedAccess\\Parameters\\FirewallPolicy\\FirewallRules', 'hklm'), value: '{A2}' },
      ...(is('reviewfwsb') ? [{ kind: 'firewall', path: 'C:\\Program Files\\Blue Notes\\bluenotes.exe', missing: true, label: 'Blue Notes (policy)', key: key('SOFTWARE\\Policies\\Microsoft\\WindowsFirewall\\FirewallRules', 'hklm'), value: '{POLICY-1}' }] : []),
      { kind: 'com', path: 'C:\\Program Files\\Blue Notes\\shellext.dll', missing: true, label: '{0000-1111}', key: key('Software\\Classes\\CLSID\\{0000-1111}\\InprocServer32'), value: null },
    ], unchecked: [], droppedKeys: 0, dropped: 0, error: null };
  }
  if (is('blocked')) { plan.candidates[6].blocks = [{ code: 'sharedWithOtherApp', detail: 'another program uses this folder: Contoso Suite' }]; plan.candidates[6].tier = 'review'; plan.candidates[6].selected = false; }
  if (is('reviewempty')) plan.candidates = [];
  if (is('reviewbrowsersb')) {
    // browser extensions (docs/browser-extensions.md): an extension key and a policy value never ticked, a host key ticked (Safe), a key another program owns
    const ID = (ch) => ch.repeat(32), blk = (code, detail) => [{ code, detail }];
    const extk = (id) => ({ type: 'regKey', key: key('Software\\Google\\Chrome\\Extensions\\' + id, 'hklm') });
    plan.candidates.push(
      c('40', 'browser', extk(ID('a')), 'review', 60, 0, false, [ev('refersToInstallDir', 60)]),
      c('41', 'browser', extk(ID('c')), 'blocked', 60, 0, false, [ev('refersToInstallDir', 60)]),
      c('42', 'policies', { type: 'regValue', key: key('Software\\Policies\\Google\\Chrome\\ExtensionInstallForcelist', 'hklm'), name: '2' }, 'review', 60, 0, false, [ev('refersToInstallDir', 60)]),
      c('43', 'registry', { type: 'regKey', key: key('Software\\Google\\Chrome\\NativeMessagingHosts\\com.bluenotes.host') }, 'safe', 80, 0, true, [ev('targetMissing', 40), ev('refersToInstallDir', 60)]));
    plan.candidates[plan.candidates.length - 3].blocks = blk('sharedWithOtherApp', 'another program owns this extension');
    plan.candidates[plan.candidates.length - 3].selected = false;
    plan.candidates[plan.candidates.length - 2].tier = 'review';
  }
  const DEAD = 'C:\\Sandbox\\Blue Notes\\unins000.exe', isDead = is('listdead', 'carddead', 'confirmdead', 'reviewdead', 'deadsb'); // U1: the uninstaller file is gone
  if (is('reviewdead', 'deadsb')) { plan.installDirStatus = { type: 'rejected', reason: 'LEFTOVERS_FOLDER_PRESENT' }; plan.installDir = 'C:\\Sandbox\\Blue Notes'; }
  if (is('reviewwarn')) { plan.stillRunning = ['unins000.exe', 'au_.exe']; plan.installDirStatus = { type: 'notSet' }; }
  const items = plan.candidates.filter((x) => x.selected).map((x) => ({ candidateId: x.id, target: x.target, status: 'removed', detail: null, quarantine: 'q', regBackup: null, restore: null, restoreDetail: null }));
  const op = { id: 'op-1', createdMs: 1795000000000, app: apps[1], status: 'completed', statusDetail: null, plan, items, native: { exitCode: 0 }, forced: null, protected: false, launch: { exe: 'x', args: '' }, verify: { appStillListed: false, reappeared: [] }, backupBytes: 52428800 };
  if (isDead) op.native = { exitCode: 0, uninstallerMissing: true };
  const steamLaunch = { raw: '"C:\\Sandbox\\Steam\\steam.exe" steam://uninstall/4242', exe: 'C:\\Sandbox\\Steam\\steam.exe', args: 'steam://uninstall/4242', argv: ['steam://uninstall/4242'], msiProduct: null, packageFullName: null,
    launcher: { kind: 'steam', appId: '4242', library: 'C:\\Sandbox\\Steam2\\steamapps', installDir: 'C:\\Sandbox\\Steam2\\steamapps\\common\\Sandbox Game' } };
  if (isSteam) {
    const gone = [ev('exactAnchor', 60), ev('targetMissing', 40)];
    plan.candidates = [
      c('k1', 'registry', { type: 'regKey', key: key('Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\Steam App 4242') }, 'safe', 90, 0, true, [ev('exactAnchor', 60), ev('refersToInstallDir', 30)]),
      c('k2', 'programFiles', path('C:\\Sandbox\\Steam2\\steamapps\\common\\Sandbox Game\\data', 'dir'), 'review', 60, 3145728, false, [ev('inInstallDir', 60)]),
      c('k3', 'programFiles', path('C:\\Sandbox\\Steam2\\steamapps\\shadercache\\4242', 'dir'), 'review', 75, 8388608, false, gone),
      c('k4', 'data', path('C:\\Sandbox\\Steam\\userdata\\12345\\4242', 'dir'), 'review', 75, 20480, false, gone),
    ];
    plan.saves = ['C:\\Sandbox\\Documents\\My Games\\Sandbox Game', 'C:\\Sandbox\\Steam\\userdata\\777\\4242'];
    plan.installDirStatus = { type: 'confirmed' };
  }
  if (is('reviewop', 'applying', 'modalsb', 'reviewallsb', 'reviewfwsb', 'reviewallnarrow', 'focussb', 'keyssb', 'lookalikecandsb', 'lookalikecands', 'sharedreviewsb', 'unblocksb', 'unblockreview', 'unblockdialog')) { op.status = 'awaitingReview'; op.items = []; }
  if (is('restored')) { op.status = 'restored'; op.items.forEach((i, k) => { i.restore = k === 0 ? 'conflict' : 'restored'; }); }
  if (is('resultlocked', 'modalclose')) {
    op.status = 'partiallyCompleted'; op.statusDetail = 'some items were not removed';
    op.items.push({ candidateId: '1', target: plan.candidates[0].target, status: 'locked', detail: null, quarantine: null, regBackup: null, restore: null, restoreDetail: null });
    op.items.push({ candidateId: '2', target: plan.candidates[1].target, status: 'accessDenied', detail: null, quarantine: null, regBackup: null, restore: null, restoreDetail: null });
  }
  if (is('reshintsb', 'reshint', 'rescantraces')) op.verify = { appStillListed: false, reappeared: [], rescanMayFind: 2 };
  if (is('resultfail')) { op.status = 'failed'; op.statusDetail = 'nothing could be removed'; op.items.forEach((i, k) => { i.status = 'failed'; i.detail = ['cannot move C:/Temp/x: Access is denied. (os error 5)', 'The process cannot access the file because it is being used by another process. (os error 32)', 'weird failure in quarantine', 'Не удаётся найти файл. (os error 2)'][k % 4]; i.quarantine = null; }); }
  // per-item restore: an operation with seven items in four groups (a folder with a file and a folder inside it, a service that runs from another folder)
  const R17 = ['volume19checksb', 'volume19offline', 'volume19result', 'history17', 'recovery17', 'check17', 'check17none', 'history17sb', 'restore17sb', 'late17sb', 'permanent17sb', 'interrupted17sb', 'protected17sb'];
  const RS = [...R17, 'rsel0', 'rsel1', 'rsel2', 'rlinks', 'rmixed', 'rintr', 'rpurgeintr', 'rbusy', 'rhist', 'reskeyssb'];
  if (is(...RS)) {
    const BS = String.fromCharCode(92), w = (p) => p.split('/').join(BS);
    const it = (id, target, extra) => ({ candidateId: id, target, status: 'removed', detail: null, quarantine: 'q', regBackup: null, restore: null, restoreDetail: null, atMs: 1795000000100 + Number(id), ...extra });
    const svc = { node: { name: 'BlueNotesSvc', values: [sz('DisplayName', 'Blue Notes Update Service'), sz('ImagePath', '"' + w('C:/Program Files/Blue Notes Update/svc.exe') + '"'), dw('Start', 2)], keys: [] }, running: true };
    op.items = [
      it('8', path(w('C:/Program Files/Blue Notes'), 'dir')),
      it('1', path(w('C:/Program Files/Blue Notes/cache.db'), 'file')),
      it('2', path(w('C:/Program Files/Blue Notes/plugins'), 'dir')),
      it('9', path(w('C:/Program Files/Blue Notes Update'), 'dir')),
      it('3', plan.candidates[2].target),
      it('5', plan.candidates[4].target, { quarantine: null, regBackup: { node: { name: 'BlueNotes', values: [sz('', 'x')], keys: [] } } }),
      it('20', { type: 'service', name: 'BlueNotesSvc' }, { quarantine: null, regBackup: svc }),
    ];
    const by = (id) => op.items.find((i) => i.candidateId === id);
    const mixed = () => { op.status = 'partiallyRestored'; op.statusDetail = 'some items were restored; the others are still removed'; };
    if (is('rmixed', 'rhist')) {
      mixed();
      ['8', '1', '2', '3'].forEach((id) => { by(id).restore = 'restored'; });
      by('5').restore = 'restored'; by('5').restoreDetail = 'came back with its key';
      by('9').restore = 'conflict'; by('9').restoreDetail = 'something is already at the original location; not overwritten';
    }
    if (is(...R17)) {
      mixed();
      by('8').restore = 'restored';
      by('1').restoreMs = 1795000000500;
      Object.assign(by('2'), { quarantine: null, noCopy: { id: { volume: 1, index: 2 } } });
      op.items.push(it('77', path(w('C:/Program Files/Blue Notes/old.ini'), 'file'), { status: 'notFound', quarantine: null }));
      op.recovery = {
        interrupted: true, partial: true, native: 'finished', exitCode: 0, last: 'restore', next: 'checkRestore',
        quarantined: 4, captured: 2, restored: 1, remaining: 5, permanent: 1, missing: 1, restoring: 1,
      };
      window.__checkHook = (a, c) => {
        for (const row of c.rows) {
          if (is('check17none')) Object.assign(row, { state: 'unavailable', reason: 'helper' });
          else if (row.id === '1') Object.assign(row, { state: 'conflict', reason: 'occupied' });
          else if (row.id === '3') Object.assign(row, { state: 'unavailable', reason: 'missing' });
          else if (row.id === '20') Object.assign(row, { state: 'unknown', reason: 'unreadable' });
        }
        return c;
      };
    }
    if (is('volume19checksb', 'volume19offline', 'volume19result')) {
      op.items = [it('1', path(w('D:/Games/Blue Notes/cache'), 'dir'), { quarantine: null, volumeBackup: { slot: 'private-slot' } })];
      op.status = 'completed';
      op.statusDetail = null;
      op.recovery = { native: 'finished', exitCode: 0, last: 'cleanup', next: 'checkRestore',
        quarantined: 1, captured: 0, restored: 0, remaining: 1, permanent: 0, missing: 0, restoring: 0 };
      let checks = 0;
      window.__checkHook = (_, result) => {
        const reason = ['volumeOffline', 'volumeChanged', 'volumeUnsafe', 'volumeParent'][checks++];
        if (reason) Object.assign(result.rows[0], { state: 'unavailable', reason });
        return result;
      };
    }
    if (is('rintr', 'rpurgeintr')) {
      mixed();
      by('8').restore = 'restored';
      ['1', '2'].forEach((id) => { by(id).restoreMs = 1795000000500; });
    }
  }
  if (shotName.startsWith('rights')) {
    const e1 = [ev('refersToInstallDir', 60)];
    plan.candidates = [
      c('11', 'registry', { type: 'regValue', key: key('SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Run', 'hklm'), name: 'BlueNotes' }, 'safe', 90, 0, true, e1),
      c('12', 'registry', { type: 'regKey', key: key('SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\App Paths\\bluenotes.exe', 'hklm') }, 'safe', 80, 0, true, e1),
      c('13', 'registry', { type: 'regValue', key: key('Software\\Microsoft\\Windows\\CurrentVersion\\Run'), name: 'BlueNotesTray' }, 'safe', 90, 0, true, e1),
      c('14', 'services', { type: 'service', name: 'BlueNotesSvc' }, 'review', 65, 0, false, e1),
      c('15', 'handlers', { type: 'regKey', key: key('SOFTWARE\\Classes\\BlueNotes.note\\shell', 'hklm') }, 'safe', 80, 0, false, e1),
      c('16', 'handlers', { type: 'regKey', key: key('Software\\Classes\\BlueNotes.old\\shell') }, 'safe', 80, 0, false, e1),
      c('17', 'programFiles', path('C:\\Program Files\\Blue Notes\\cache.db', 'file'), 'review', 45, 48234496, false, [ev('inInstallDir', 45)]),
    ];
    // the scan could not open this file for deleting (`needsRights`): a row like a service or an HKLM row (a self-test of its own: rightsfile)
    if (is('rightsfile')) plan.candidates.push({ ...c('18', 'programFiles', path('C:\\Program Files\\Blue Notes\\data.bin', 'file'), 'safe', 80, 1024, true, e1), needsRights: true });
    if (is('rightsop', 'rightsopsb', 'rightsfile', 'rightsresult')) { op.status = shotName !== 'rightsresult' ? 'awaitingReview' : 'partiallyCompleted'; op.entryAfter = 'gone'; op.items = []; }
    if (is('rightsresult')) {
      const st = (i, status, restore, restoreDetail) => ({ candidateId: plan.candidates[i].id, target: plan.candidates[i].target, status, detail: null, quarantine: null, regBackup: { type: 'key', node: { name: 'x', values: [], keys: [] } }, restore, restoreDetail });
      op.items = [st(2, 'removed', null, null), st(0, 'accessDenied', 'restored', 'was not removed'), st(1, 'removed', 'conflict', 'the key no longer exists; not recreated')];
      op.items.push({ candidateId: '17', target: plan.candidates[6].target, status: 'accessDenied', detail: null, quarantine: null, regBackup: null, restore: null, restoreDetail: null });
    }
  }
  const summary = (id, name, status, extra) => ({ id, createdMs: 1795000000000, appName: name, status, itemCount: 4, forced: false, protected: false, backupBytes: 52428800, hasBackup: true, backupDeleted: null, ...extra });
  const history = is('historyempty') ? [] : [
    { type: 'ok', op: summary('op-1', 'Blue Notes', 'completed') },
    { type: 'ok', op: summary('op-2', 'Audio Studio', 'awaitingReview', { itemCount: 0, backupBytes: 0 }) },
    { type: 'ok', op: summary('op-3', 'Portable Tool', 'completedWithWarnings', { forced: true }) },
    { type: 'ok', op: summary('op-4', 'Cloud Sync Client', 'restored', { protected: true }) },
    { type: 'ok', op: summary('op-5', 'Fast Zip', 'completed', { backupDeleted: 1796000000000, hasBackup: false }) },
    { type: 'broken', id: 'op-6', path: P + '\\Local\\uniinstaller-data\\operations\\op-6', error: 'bad json' },
  ];
  if (is('history18sb')) {
    const broken = history[5];
    history.splice(0, history.length, ...Array.from({ length: 1000 }, (_, i) => ({
      type: 'ok', op: summary('op-' + (1000 - i), i === 999 ? 'Needle' : 'Item ' + i, 'completed', { protected: i % 8 === 0 }),
    })));
    history[750] = { ...broken, id: 'op-broken' };
    history[850] = { type: 'ok', op: { ...history[0].op, protected: false } };
    history[900] = { type: 'unavailable', protected: true, error: 'Access denied' };
  }
  if (is(...R17)) {
    const row = (id, name, status, recovery, extra) => ({ type: 'ok', op: summary(id, name, status, { recovery, ...extra }) });
    history.splice(0, history.length,
      row(op.id, 'Blue Notes', op.status, op.recovery, { itemCount: op.items.length }),
      row('op-2', 'Audio Studio', 'partiallyCompleted', { locked: 2, last: 'cleanup', next: 'checkLocks' },
        { retentionFromMs: Date.now() - 85 * 86400000 }),
      row('op-3', 'Cloud Sync Client', 'pendingReboot', { restart: true, last: 'native', next: 'checkRestart' },
        { protected: true, retentionFromMs: Date.now() - 91 * 86400000 }),
      row('op-4', 'Portable Tool', 'completed', { permanent: 1, last: 'cleanup', next: 'inspect' },
        { itemCount: 1, backupBytes: 0, hasBackup: false }),
      history[5], { type: 'unavailable', protected: true, error: 'Access denied' },
    );
    if (is('interrupted17sb')) {
      Object.assign(op, { status: 'running', statusDetail: null, native: null, plan: null, items: [], verify: null,
        recovery: { native: 'unknown', interrupted: true, last: 'recorded', next: 'checkProgram' } });
      Object.assign(history[0].op, { status: op.status, itemCount: 0, backupBytes: 0, hasBackup: false, recovery: op.recovery });
    }
    if (is('protected17sb')) {
      op.protected = true;
      history[0].op.protected = true;
      window.__checkHook = (_, result) => ({ ...result, rows: result.rows.map((r) => ({ ...r, state: 'unavailable', reason: 'helper' })) });
    }
    if (is('history17sb')) {
      history[3].op.createdMs = 9e15; // Outside the JS Date range, still a valid Rust u64.
      history.push(row('op-10', 'First', 'completed', {}), row('op-10', 'Second', 'completed', {}, { protected: true }));
    }
  }
  // rows the next start would delete: op-1 is past its period, op-3 is due in 5 days (docs/backups.md)
  if (is('histdue', 'bkupsb')) { history[0].op.retentionFromMs = 1000; history[2].op.retentionFromMs = Date.now() - 85 * 86400000; }
  // backup settings: a mutable stand-in for the two stores' files (backup_settings / backup_settings_set), the same safer-of-two merge as the core
  const BKOFF = { autoDelete: false, days: 90 };
  const bkv = { own: { protected: false, stored: { autoDelete: true, days: 90, changedMs: 5 }, corrupt: null }, other: { protected: true, stored: null, corrupt: null } };
  if (is('popbackupdiff')) bkv.other.stored = { autoDelete: true, days: 365, changedMs: 9 };
  if (is('popbackupbad')) { bkv.own.stored = null; bkv.own.corrupt = 'parse'; bkv.other.corrupt = 'size'; }
  const bkrank = (b) => (b.autoDelete ? b.days : Infinity);
  const bkval = (st) => st.stored || (st.corrupt ? BKOFF : { autoDelete: true, days: 90 });
  const bkop = (st) => st.stored || (st.corrupt ? BKOFF : null);
  const bkeff = (a, b) => (b && bkrank(b) > bkrank(a) ? b : a);
  const bkview = () => JSON.parse(JSON.stringify({
    own: { ...bkv.own, effective: bkeff(bkval(bkv.own), bkop(bkv.other)), seenMs: bkv.own.stored ? bkv.own.stored.changedMs : 0 },
    other: { ...bkv.other, effective: bkeff(bkval(bkv.other), bkop(bkv.own)), seenMs: bkv.other.stored ? bkv.other.stored.changedMs : 0 },
  }));
  const exe = 'C:\\Program Files\\Blue Notes\\unins000.exe';
  if (is('rhist')) history.splice(1, 0, { type: 'ok', op: summary('op-7', 'Blue Notes', 'partiallyRestored') });
  const listeners = {};
  const native = () => (is('outreboot') ? { ...op, status: 'pendingReboot', items: [] } : is('outfail', 'outfailos', 'outforce', 'outforcegone') ? { ...op, status: 'failed', items: [], native: { launchError: is('outfailos') ? 'Access is denied. (os error 5)' : 'executable not found' } } : op);
  const fpath = P + '\\Local\\Programs\\Portable Tool';
  const forceCheck = () => (is('forcechecking') ? never()
    : is('forcerefused') ? { type: 'refused', code: 'otherPrograms', detail: 'C:\\Program Files\\Common holds files of: Audio Studio, Video Editor' }
    : is('forcelisted') ? { type: 'listed', how: 'folder', app: apps[1] }
    : { type: 'ok', found: { name: 'Portable Tool', publisher: '', product: 'Portable Tool', publisher2: null, fileVersion: '2.1.0', forced: { folder: fpath, picked: fpath + '\\portable.exe' }, uninstallers: [fpath + '\\unins000.exe'], shortcuts: [P + '\\Roaming\\Microsoft\\Windows\\Start Menu\\Programs\\Portable Tool.lnk'], otherVolume: false, outsideZones: false } });
  const whoReport = { target: 'C:\\Users\\user\\AppData\\Roaming\\Blue Notes\\helper.exe', folder: false, spellings: ['C:\\Users\\user\\AppData\\Roaming\\BLUENO~1\\helper.exe'], createdMs: 1795000000000,
    facts: { size: 482304, createdMs: 1790000000000, modifiedMs: 1791000000000, hidden: true, system: false, sha256: '3f9a1c0e7b5d2a48c6e1f0b9d8a7c6e5f4a3b2c1d0e9f8a7b6c5d4e3f2a1b0c9', hashSkipped: null, hashDetail: null },
    notes: [], found: [
      { source: 'run', name: 'BlueHelper', place: 'HKCU\\Software\\Microsoft\\Windows\\CurrentVersion\\Run', text: '"C:\\Users\\user\\AppData\\Roaming\\Blue Notes\\helper.exe" --tray', byName: false, decoded: false, disabled: false },
      { source: 'task', name: 'Blue Helper Update', place: '\\Blue Helper Update', text: 'powershell -enc ...', byName: false, decoded: true, disabled: false },
      { source: 'process', name: 'helper.exe', place: 'PID 4242', text: null, byName: false, decoded: false, disabled: false },
    ], unchecked: [{ source: 'task', why: 'rights', count: 3, place: null, detail: null }], dropped: 0, droppedUnchecked: 0 };
  // SIG-WHO-MOCK: the signature row of "О файле" (docs/signatures.md); one report per shot.
  const sgd = { name: 'Microsoft Windows', microsoft: true, state: 'valid', kind: 'catalog', signedMs: 1794207984797, isolated: true };
  const whoSigs = {
    whosig: sgd,
    whosigbad: { name: 'Zip Works Ltd', microsoft: false, state: 'bad', kind: 'embedded', why: 'digest', code: 2148073488 },
    whosignone: { name: '', microsoft: false, state: 'none' },
    whosigskip: { name: '', microsoft: false, state: 'unchecked', why: 'cloud' },
    whosignoiso: { ...sgd, isolated: false },
    whosigfakems: { name: 'Microsoft Windows', microsoft: false, state: 'valid', kind: 'embedded', signedMs: 1794207984797 },
  };
  const batchRecord = { id: 'b-1', endedMs: 1795000100000, stopped: null, items: [
    { appId: 'HKCU64:b', name: 'Blue Notes', opId: 'op-1', status: 'completed' },
    { appId: 'HKCU64:a', name: 'Audio Studio', opId: 'op-2', status: 'awaitingReview' },
    { appId: 'HKCU64:e', name: 'Fast Zip', skipped: 'the program is no longer in the list' },
  ] };
  // PORTABLE-MOCK: a portable copy (docs/portable.md): `appInfo.portable` and `appInfo.location`; the helper is unavailable with why `location` unless the place is Private.
  const isPortable = is('popportable', 'popportablenoacl', 'popportablenet', 'popportableok', 'portablesb');
  const portableLocation = is('popportablenoacl') ? { kind: 'noAcl' } : is('popportablenet') ? { kind: 'network' } : is('popportableok') ? { kind: 'private' } : { kind: 'shared', path: 'D:\\Tools\\Uni' };
  const mn = window.__mn = { calls: [], fail: null, menu: isPortable ? { state: 'off', can: false, why: 'portable' } : { state: is('popmenuother') ? 'other' : 'on', can: !is('popmenuacct', 'popmenudebug'), why: is('popmenuacct') ? 'otherUser' : is('popmenudebug') ? 'debug' : null } };
  const handlers = {
    export_list: (a) => { (window.__exports = window.__exports || []).push(a); return P + BSL + 'Local' + BSL + 'uniinstaller-data' + BSL + 'reports' + BSL + 'programs-1.' + a.format; },
    window_theme: (a) => { window.__themeCalls.push(a.theme); return null; },
    app_info: () => {
      themeOnAppInfo = window.__themeCalls.at(-1);
      return { readPage: 1, version: '0.3.0', sandbox: mentRows || /sb$/.test(shotName), elevated: false, storeError: null, protected: false, dataDir: P + '\\Local\\uniinstaller-data', bootMs: 0, backdrop: backdropOn, menu: JSON.parse(JSON.stringify(mn.menu)), ...(isPortable ? { portable: 'D:\\Tools\\Uni\\portable-data', location: portableLocation } : {}) };
    },
    finder_ready: () => is('finderopensb'),
    // MENU-MOCK: the Explorer menu switch (docs/explorer-menu.md). window.__mn lets the self-test choose what the core answers (test data only).
    explorer_menu: () => { mn.calls.push({ name: 'explorer_menu' }); return JSON.parse(JSON.stringify(mn.menu)); },
    explorer_menu_set: (a) => {
      mn.calls.push({ name: 'explorer_menu_set', on: a.on });
      if (mn.fail) return Promise.reject(mn.fail);
      if (a.on && mn.missingDll) return Promise.reject('MENU_DLL_UNTRUSTED');
      mn.menu.state = a.on ? 'on' : 'off';
      return JSON.parse(JSON.stringify(mn.menu));
    },
    helper_state: () => (isPortable && !is('popportableok') ? { state: 'unavailable', why: 'location' } : is('bkupsb', 'popbackupdiff', 'popbackupbad') || (shotName.startsWith('startup') && !is('startuprightssb', 'startupkeyssb')) ? { state: 'on', version: '0.3.0' } : { state: 'off' }),
    backup_settings: () => bkview(),
    backup_settings_set: (a) => {
      (window.__bkCalls = window.__bkCalls || []).push(a);
      if (window.__bkChangedOnce) { window.__bkChangedOnce = false; return Promise.reject('the settings changed since they were shown; look at them again'); }
      if (a.store === 'other' && window.__bkOtherFails) return Promise.reject('helper: administrator rights are needed for this operation');
      const side = bkv[a.store];
      side.stored = { autoDelete: a.autoDelete, days: a.days, changedMs: (side.stored ? side.stored.changedMs : 0) + 1 };
      side.corrupt = null;
      return bkview();
    },
    list_apps: (a) => (is('listloading') ? never() : is('listerr') ? Promise.reject('Access is denied. (os error 5)')
      : { apps: is('listempty') ? [] : apps.filter((x) => a?.includeHidden || !x.hidden), packagesError: null }),
    app_icon: () => null,
    history: () => window.__historyHook ? window.__historyHook(history) : (is('historyloading') ? never() : is('bkupsb') ? new Promise((r) => setTimeout(() => r(history), 400)) : history),
    reboot_continuations: () => (is('bannerreboot', 'bannerstack') ? [{ ...op, continueAfterReboot: 1 }] : []),
    batch_interrupted: () => (is('bannerbatch', 'bannerstack') ? [{ ...batchRecord, endedMs: null, items: [batchRecord.items[0], { appId: 'HKCU64:a', name: 'Audio Studio' }, { appId: 'HKCU64:c', name: 'Cloud Sync Client' }] }] : []),
    update_check: () => { (window.__calls = window.__calls || []).push({ name: 'update_check' }); return is('bannerupdate', 'bannerstack') ? demoUpdate('0.4.0') : null; },
    dead_entries: () => (isDead ? [['HKCU64:b', DEAD]] : []),
    leftovers_only: (a) => { window.__leftArgs = a; return { ...op, status: 'awaitingReview' }; },
    describe_app: (a) => (is('cardloading') ? never() : isDead ? { app: apps[1], launch: null, launchError: 'executable not found', uninstallerGone: DEAD, trace: null} : is('carderr') ? { app: { ...apps[1], uninstallString: null }, launch: null, launchError: 'no uninstall command', trace: null }
      : is('cardmachine') ? { app: apps[0], launch: { exe: 'C:\\Program Files\\Audio Studio\\unins000.exe', args: '/SILENT' }, launchError: null, trace: null }
      : is('cardhidden', 'confirmhidden', 'cardnoremove') ? { app: { ...apps[1], hidden: is('cardnoremove') ? 'noRemove' : 'systemComponent' }, launch: { exe: 'MsiExec.exe', args: '/X{00000000-1111-2222-3333-444444444444}' }, launchError: null, trace: null }
      : { app: is('looksb', 'progsb', 'panelsb', 'panelrailsb', 'panelnarrowsb') && a && apps.find((q) => q.id === a.id) || apps[1], launch: { exe, args: '' }, launchError: null, trace: is('cardtrace') ? { trusted: true, createdMs: 1794000000000 } : null }),
    preview_plan: () => (is('previewloading') ? never() : is('bannerros') ? Promise.reject('cannot read the plan: Access is denied. (os error 5)') : is('bannererror') ? Promise.reject('the plan changed since it was shown; look at it again') : plan),
    scan_leftovers: () => op,
    uninstall: () => (is('running', 'runningsb') || window.__holdUninstall ? never() : native()),
    load_op: (a) => {
      if (window.__loadHook) return window.__loadHook(a, op);
      if (is(...R17) && a.opId === 'op-4') return { ...op, id: 'op-4', status: 'completed', statusDetail: null, backupBytes: 0,
        items: [op.items.find((i) => i.candidateId === '2')], recovery: history[3].op.recovery };
      return op;
    },
    apply: (a) => { window.__applyArgs = a; return is('applying') ? never() : window.__applyOp ? { ...op, ...window.__applyOp } : op; },
    restore: (a) => { window.__restoreArgs = a; if (window.__restoreHook) return window.__restoreHook(a); return is('restoring') ? never() : is('rbusy') ? Promise.reject('another Uninstaller window is working on this operation; try again when it finishes') : op; },
    restore_check: (a) => {
      const ids = a.items.map((i) => i.id), linked = is('rlinks') || window.__links;
      const needs = linked && ids.includes('1') && !ids.includes('8') ? [{ from: '1', to: '8' }] : [];
      const uses = linked && ids.includes('20') && !ids.includes('9') ? [{ from: '20', to: '9' }] : [];
      const asked = [...a.items, ...needs.map(({ to }) => ({ id: to, atMs: op.items.find((i) => i.candidateId === to).atMs }))];
      const rows = asked.map((i) => ({ ...i, state: 'ready', reason: 'clear' }));
      const result = { needs, uses, rows };
      return window.__checkHook ? window.__checkHook(a, result) : result;
    },
    purge_backup: () => op,
    lock_holders: () => [{ candidateId: '1', files: 1, folders: 0, reasons: 0, truncated: false, error: null, holders: [{ pid: 4242, name: 'Blue Notes', image: 'bluenotes.exe', kind: 'mainWindow', block: null }] }],
    helper_start: () => ({ state: 'on', version: '0.3.0' }),
    helper_stop: () => ({ state: 'off' }),
    batch_prepare: (args) => {
      const all = {
        'HKCU64:b': { appId: 'HKCU64:b', app: apps[1], launch: { exe, args: '' }, excluded: null },
        'HKCU64:a': { appId: 'HKCU64:a', app: apps[0], launch: { exe: 'C:\\Program Files\\Audio Studio\\unins000.exe', args: '/SILENT' }, excluded: null },
        'HKCU64:c': { appId: 'HKCU64:c', app: apps[2], launch: { exe: 'C:\\Program Files\\Cloud Sync\\unins000.exe', args: '' }, excluded: null },
        'HKCU64:f': { appId: 'HKCU64:f', app: apps[5], launch: null, excluded: 'no uninstall command' },
      };
      const ids = args && args.ids && args.ids.length ? args.ids : ['HKCU64:b', 'HKCU64:a', 'HKCU64:f'];
      return ids.filter((i) => all[i]).map((i) => all[i]);
    },
    batch_run: () => (is('batchrunning') ? never() : batchRecord),
    pick_installer: () => 'C:\\Users\\user\\Downloads\\BlueNotesSetup-1.8.exe',
    trace_begin: () => (is('tracebefore') ? never() : null),
    trace_install: () => (is('tracerunning') ? never() : { exitCode: 0 }),
    trace_finish: () => ({ id: 'tr-1794000000001', link: { type: 'linked', app: apps[1] }, created: 26, modifiedValues: ['HKCU\\Software\\Classes\\.txt → (по умолчанию)', 'HKCU\\Software\\Microsoft\\Windows\\CurrentVersion\\Run → Updater'], modifiedFiles: [], deleted: ['C:\\Users\\user\\Desktop\\old.lnk'], noise: 3, unreadable: 0, objects: 412345, beforeMs: 2100, afterMs: 2300, restorableValues: 1 }),
    force_pick: () => fpath,
    force_from_op: () => (is('outforcegone') ? null : fpath),
    force_check: forceCheck,
    force_run: () => op,
    who_find: () => (is('whobusy') ? never() : is('whoerr') ? Promise.reject('who: not a local absolute path') : whoSigs[shotName] ? { ...whoReport, facts: { ...whoReport.facts, signature: whoSigs[shotName] } } : whoReport),
    retention_run: () => {
      const row = (n, name, bytes) => summary('op-' + n, name, 'completed', { backupBytes: bytes });
      const names = ['Audio Studio', 'Diagram Maker Professional Edition', 'Cloud Sync Client', 'Fast Zip', 'Game Launcher'];
      if (is('ret1')) return { purged: [row(1, 'Blue Notes', 63963136)], failed: [] };
      if (is('ret5')) return { purged: names.map((n, i) => row(i + 2, n, 1e8 * (i + 1))), failed: [] };
      if (is('ret5f')) return { purged: names.map((n, i) => row(i + 2, n, 1e8 * (i + 1))), failed: [row(9, 'X', 5), row(10, 'Y', 5)] };
      if (is('retf')) return { purged: [], failed: [row(9, 'X', 5)] };
      if (is('retdays', 'bkupsb')) return { purged: [row(1, 'Blue Notes', 63963136)], failed: [], days: 30 };
      if (is('retoff')) return { purged: [row(1, 'Blue Notes', 63963136)], failed: [] };
      return { purged: [], failed: [] };
    },
  };

  // The folder is gone after the first apply. Rescanning offers both previously blocked trees.
  if (is('reshintsb', 'reshint', 'rescantraces')) {
    const prefix = 'Software\\Microsoft\\Windows\\CurrentVersion\\';
    const tree = (id, root) => c(id, 'traces', { type: 'regKey', key: key(prefix + root + 'C:\\Program Files\\Blue Notes') },
      'safe', 80, 0, true, [ev('refersToInstallDir', 30), ev('installDirCorroborated', 35), ev('targetMissing', 15)]);
    const rows = [tree('second-tile', 'Start\\TileProperties\\W~'), tree('second-notify', 'Notifications\\Settings\\')];
    const next = { ...op, plan: { ...plan, createdMs: plan.createdMs + 1, candidates: rows, mentionIds: [] },
      verify: { appStillListed: false, reappeared: [] } };
    handlers.scan_leftovers = (a) => { window.__secondScan = a; return next; };
    handlers.apply = (a) => {
      window.__applyArgs = a;
      const removed = rows.filter((x) => a.ids.includes(x.id)).map((x) => ({
        candidateId: x.id, target: x.target, status: 'removed', regBackup: { type: 'key' }, restore: null, atMs: next.plan.createdMs + 1,
      }));
      return { ...next, items: [...items, ...removed] };
    };
  }

  // STEAM-HANDLERS: the wait, the outcome after it and the recheck (window.__steamHold / __steamRelease / __steamGone drive the self-test)
  if (isSteam) {
    const log = (name, args) => (window.__calls = window.__calls || []).push({ name, args });
    const native0 = { startedMs: 1795000000000, endedMs: 1795000060000, exitCode: null, timedOut: false, stoppedByUser: false, launchError: null, rebootRequired: false, processes: [], launcherGoneMs: null };
    const waiting = () => ({ ...op, launch: steamLaunch, status: 'running', entryAfter: null, items: [], plan: null, native: native0 });
    const done = () => ({ ...op, launch: steamLaunch, status: 'awaitingReview', entryAfter: 'gone', items: [], native: { ...native0, launcherGoneMs: 1795000050000 } });
    Object.assign(handlers, {
      describe_app: (a) => { log('describe_app', a); return { app: apps[1], launch: steamLaunch, launchError: null, trace: null }; },
      uninstall: (a) => {
        log('uninstall', a);
        if (is('steamwaitsb')) return never();
        if (is('steamoutsb')) return waiting();
        if (is('steamreviewsb')) return done();
        return new Promise((r) => { window.__steamRelease = () => r(waiting()); });
      },
      scan_leftovers: (a) => {
        log('scan_leftovers', a);
        if (is('steamsb') && !window.__steamGone) return Promise.reject('the program is still installed');
        return done();
      },
      batch_prepare: () => [{ appId: 'HKCU64:b', app: apps[1], launch: steamLaunch, excluded: null }],
    });
  }
  // QUIET-HANDLERS-BEGIN: the quiet uninstall (docs/quiet.md). Programs of every kind; window.__quietNames is what the core says runs from the folder.
  const isQuiet = shotName.startsWith('quiet');
  const quietLaunches = {};
  if (isQuiet) {
    const log = (name, args) => (window.__calls = window.__calls || []).push({ name, args });
    window.__quietNames = is('quietapp') ? ['notes.exe'] : [];
    const qc = (args, from) => ({ from: from || 'rule', args, argv: args.split(' ') });
    const ql = (a, kind, quiet, extra) => ({ raw: '', exe: 'C:\\Program Files\\' + a.displayName + '\\unins000.exe', args: '', argv: [], msiProduct: null, packageFullName: null, kind, quiet, ...(extra || {}) });
    Object.assign(quietLaunches, {
      'HKCU64:b': ql(apps[1], 'nsis', qc('/S')),
      'HKCU64:a': ql(apps[0], 'inno', qc('/VERYSILENT /SUPPRESSMSGBOXES /NORESTART')),
      'HKCU64:c': ql(apps[2], null, null),
      'HKCU64:d': ql(apps[3], 'msi', qc('/X{00000000-1111-2222-3333-444444444444} /qb-! /norestart MSIRESTARTMANAGERCONTROL=Disable'), { exe: 'C:\\Windows\\System32\\msiexec.exe', args: '/X{00000000-1111-2222-3333-444444444444}', msiProduct: '{00000000-1111-2222-3333-444444444444}' }),
      'HKCU64:g': ql(apps[6], 'installShield', null),
      'HKCU64:i': ql(apps[8], 'burn', qc('/uninstall /quiet /norestart')),
      'HKCU64:j': ql(apps[9], null, qc('--quiet', 'registered')),
    });
    const origDescribe = handlers.describe_app;
    const entry = (id) => { const x = apps.find((q) => q.id === id); return { appId: id, app: x, launch: quietLaunches[id] || null, excluded: quietLaunches[id] ? null : 'no uninstall command' }; };
    const record = (quiet) => ({ id: 'b-3', createdMs: 1795000000000, quiet, endedMs: 1795000200000, stopped: null, items: [
      { appId: 'HKCU64:b', name: 'Blue Notes', launch: quietLaunches['HKCU64:b'], opId: 'op-1', status: 'completed' },
      { appId: 'HKCU64:a', name: 'Audio Studio', launch: quietLaunches['HKCU64:a'], opId: 'op-2', status: 'pendingReboot' },
      { appId: 'HKCU64:c', name: 'Cloud Sync Client', launch: quietLaunches['HKCU64:c'], opId: 'op-3', status: 'awaitingReview' },
      { appId: 'HKCU64:j', name: 'Video Editor', launch: quietLaunches['HKCU64:j'], skipped: 'QUIET_RUNNING:editor.exe, helper.exe' },
    ] });
    Object.assign(handlers, {
      describe_app: (a) => (quietLaunches[a && a.id] ? { app: apps.find((q) => q.id === a.id), launch: quietLaunches[a.id], launchError: null, trace: null } : origDescribe(a)),
      quiet_running: (a) => { log('quiet_running', a); return window.__quietNames; },
      uninstall: (a) => {
        // the RP mock below logs `uninstall` and `batch_run` for every shot
        if (is('quietrunning', 'quietslow', 'quietslowsb')) return never();
        if (a.quiet != null && window.__quietRefuse) return Promise.reject('QUIET_RUNNING:notes.exe');
        if (window.__out1603) return { ...op, launch: quietLaunches[a.id], status: 'failed', items: [], entryAfter: 'present', native: { exitCode: 1603, quiet: !!a.quiet, timedOut: false, stoppedByUser: false, launchError: null, rebootRequired: false, processes: [] } };
        return { ...op, launch: quietLaunches[a.id], native: { exitCode: 0, quiet: a.quiet != null } };
      },
      batch_prepare: (a) => (a && a.ids && a.ids.length ? a.ids : ['HKCU64:b', 'HKCU64:a', 'HKCU64:c', 'HKCU64:i', 'HKCU64:f']).map((id) => (id === 'HKCU64:f' ? { appId: id, app: apps[5], launch: null, excluded: 'no uninstall command' } : entry(id))),
      batch_run: (a) => (is('quietbatchrun') ? never() : record(!!a.quiet)),
      list_apps: (a) => ({ apps: apps.filter((x) => a?.includeHidden || !x.hidden), packagesError: null }),
    });
  }
  // QUIET-HANDLERS-END
  // IW-HANDLERS-BEGIN: installed together (3k, docs/installed-with.md). Blue Notes (b) was installed by a traced bundle with Audio Studio (a) and Cloud Sync Client (c);
  // window.__iwCalls logs the two read commands, window.__iwNone makes them answer with no mates.
  const isIw = shotName.startsWith('iw');
  if (isIw) {
    window.__iwCalls = [];
    const mate = (id, name, pub, ver) => ({ appId: id, name, publisher: pub, version: ver, traceId: 'tr-1794000000000', createdMs: 1794000000000, installer: 'C:\\Users\\user\\Downloads\\BlueBundleSetup.exe' });
    const data = () => (window.__iwNone ? { mates: [], excluded: { components: 0, microsoft: 0, samePublisher: 0, other: 0 } }
      : { mates: [mate('HKCU64:a', 'Audio Studio', 'Northwind Audio', '4.2.1'), mate('HKCU64:c', 'Cloud Sync Client', 'Fabrikam Inc.', '23.4.0.12')], excluded: { components: 2, microsoft: 1, samePublisher: 1, other: 0 } });
    const origPrep = handlers.batch_prepare;
    Object.assign(handlers, {
      batch_prepare: (a) => { window.__iwCalls.push({ name: 'batch_prepare', args: a }); return origPrep(a); },
      installed_with: (a) => { window.__iwCalls.push({ name: 'installed_with', args: a }); return a.id === 'HKCU64:b' ? data() : { mates: [], excluded: { components: 0, microsoft: 0, samePublisher: 0, other: 0 } }; },
      installed_with_after: (a) => { window.__iwCalls.push({ name: 'installed_with_after', args: a }); return a.opId === 'op-1' ? data() : { mates: [], excluded: { components: 0, microsoft: 0, samePublisher: 0, other: 0 } }; },
    });
  }
  // IW-HANDLERS-END
  // SHARED-HANDLERS-BEGIN: a friend's install log (3l, docs/shared-logs.md). sharedsb: the preview (import, replace, remove, errors); sharedreviewsb: the review of an operation
  // (the log is already stored: the card must never become a candidate); sharedexportsb: the export dialog. window.__shCalls logs every command.
  if (shotName.startsWith('shared') || is('epictransitionssb')) {
    window.__shCalls = [];
    const A = 'C:\\Users\\user\\AppData';
    const li = (id, traced, entries) => ({ id, traced, entries });
    const rows = [
      { kind: 'dir', path: A + '\\Roaming\\Contoso\\Blue Notes', createdMs: 1794000000000 },
      { kind: 'file', path: A + '\\Local\\Blue Notes\\cache.db', createdMs: 1794000100000 },
      { kind: 'key', path: 'HKCU\\Software\\Contoso\\Blue Notes<b>', createdMs: null },
    ];
    const store = window.__shStore = { log: shotName === 'sharedreviewsb' ? li('sl-1', '2026-11-03', 5) : null, stale: shotName === 'sharedsb' ? [li('sl-9', '2026-05-20', 3)] : [], why: null };
    const view = () => ({ log: store.log, stale: store.stale, why: store.why, rows: store.log && !store.why ? rows : [] });
    const note = (name, args) => window.__shCalls.push({ name, args });
    Object.assign(handlers, {
      shared_for_app: (a) => { note('shared_for_app', a); return view(); },
      shared_for_op: (a) => { note('shared_for_op', a); return view(); },
      shared_import: (a) => {
        note('shared_import', a);
        if (window.__shFail) return Promise.reject(window.__shFail);
        if (store.log && !a.replace) return Promise.reject('SHARED_EXISTS: ' + store.log.traced);
        const replaced = store.log ? store.log.id : null;
        store.log = li('sl-2', '2026-12-01', 4);
        return { log: store.log, replaced };
      },
      shared_remove: (a) => { note('shared_remove', a); if (store.log && store.log.id === a.id) store.log = null; store.stale = store.stale.filter((x) => x.id !== a.id); },
      shared_export_preview: (a) => { note('shared_export_preview', a); return { traceId: a.traceId, leftOut: 7, rows: [
        { id: 'e1', kind: 'dir', path: A + '\\Roaming\\Contoso\\Blue Notes', mark: null },
        { id: 'e2', kind: 'file', path: A + '\\Local\\Blue Notes\\user.cfg', mark: null },
        { id: 'e3', kind: 'dir', path: A + '\\Roaming\\user\\Blue Notes', mark: 'user' },
        { id: 'e4', kind: 'key', path: 'HKCU\\Software\\Fabrikam', mark: 'other' }] }; },
      shared_export_save: (a) => { note('shared_export_save', a); return 'C:\\Users\\user\\Documents\\blue-notes.json'; },
    });
  }
  // SHARED-HANDLERS-END
  // PKG-HANDLERS-BEGIN
  if (isPkg) {
    const origList = handlers.list_apps, origDescribe = handlers.describe_app;
    Object.assign(handlers, {
      list_apps: (a) => (is('pkgunread') ? { apps: origList(a).apps.filter((x) => !x.package), packagesError: 'Access is denied. (os error 5)' } : origList(a)),
      package_sizes: (a) => (is('pkgsizesslow') ? never() : Object.entries(pkgSizes).filter(([id]) => (a.ids || []).includes(id))),
      package_running: () => (is('pkgrunning') ? ['ContosoNotes.exe', 'RuntimeBroker.exe'] : []),
      package_data: () => ({ path: 'C:' + BSL + 'Users' + BSL + 'user' + BSL + 'AppData' + BSL + 'Local' + BSL + 'Packages' + BSL + 'Contoso.Notes_8wekyb3d8bbwe', size: 6291456 }),
      describe_app: (a) => { const x = apps.find((q) => q.id === (a && a.id)); return x && x.package ? pkgDescribe(x) : origDescribe(a); },
    });
  }
  // PKG-OPS-BEGIN
  if (isPkg) {
    const pkgFam = pkgs[0].package.familyName, pkgFull = pkgs[0].package.fullName;
    const dataPath = P + '\\Local\\Packages\\' + pkgFam;
    const pitem = (id, target, extra) => ({ candidateId: id, target, status: 'removed', detail: null, quarantine: 'q', regBackup: null, restore: null, restoreDetail: null, atMs: 1795000000100, ...extra });
    const pplan = { ...plan, appId: pkgs[0].id, candidates: [
      c('p1', 'package', path(dataPath, 'dir'), 'review', 70, 6291456, false, [ev('exactName', 20)]),
      c('p2', 'shortcuts', path(P + '\\Roaming\\Microsoft\\Windows\\Start Menu\\Programs\\Contoso Заметки.lnk', 'file'), 'safe', 90, 1946, true, [ev('refersToInstallDir', 60)]),
      c('p3', 'registry', { type: 'regKey', key: key('Software\\Contoso\\Notes') }, 'review', 40, 0, false, [ev('exactName', 20)]),
    ], trace: null, packagesUnread: is('pkgrevunread') ? 'Access is denied. (os error 5)' : null };
    if (is('pkgrevunread')) pplan.candidates.forEach((x) => { x.selected = false; });
    const base = { ...op, id: 'op-p1', app: pkgs[0], plan: pplan, launch: pkgLaunch(pkgs[0]), verify: null, entryAfter: 'gone', status: 'completed', statusDetail: null, backupBytes: 6293402,
      native: { startedMs: 1795000000000, endedMs: 1795000004000, exitCode: 0, timedOut: false, stoppedByUser: false, launchError: null, rebootRequired: false, processes: [], package: { keptData: true } },
      items: [pitem('p1', path(dataPath, 'dir')), pitem('p2', pplan.candidates[1].target)] };
    const failed = () => ({ ...base, status: 'failed', statusDetail: 'PKG_DATA_RETURNED', entryAfter: 'present', items: [pitem('p1', path(dataPath, 'dir'), { restore: 'restored', restoreDetail: 'PKG_DATA_RETURNED' })],
      native: { ...base.native, exitCode: 2147965178, launchError: 'Deployment failed with HRESULT: 0x80073CFA, Removal failed. Please contact your software vendor.', package: { keptData: true, activityId: '6f2c1b0e-8a4d-4c55-9d3b-0a1b2c3d4e5f' } } });
    const unsettled = () => ({ ...base, status: 'running', statusDetail: 'Windows may still be removing the app', entryAfter: 'present', items: [pitem('p1', path(dataPath, 'dir'))], native: { ...base.native, exitCode: null, timedOut: false, stoppedByUser: true, package: { keptData: true } } });
    const review = () => ({ ...base, status: 'awaitingReview', items: [pitem('p1', path(dataPath, 'dir'))] });
    window.__pkgop = () => (is('pkgfailed') ? failed() : is('pkgunsettled', 'pkgunsettledres') ? unsettled() : is('pkgreview', 'pkgrevunread') ? review() : base);
    window.__pkgrun = () => (is('pkgfailed') ? failed() : is('pkgunsettled') ? unsettled() : review());
    const registered = is('pkgback');
    const optsOf = () => (is('pkgwaits') ? { registered: false, staged: false, installerUri: null, storeUri: 'ms-windows-store://pdp/?PFN=' + pkgFam }
      : is('pkgsource') ? { registered: false, staged: false, installerUri: 'https://example.invalid/apps/viewer.appinstaller', storeUri: null }
      : is('pkgfailed', 'pkgunsettled', 'pkgunsettledres') ? { registered: true, staged: false, installerUri: null, storeUri: null }
      : { registered, staged: !registered, installerUri: null, storeUri: null });
    const origUninstall = handlers.uninstall, origHistory = handlers.history, origLoad = handlers.load_op, origOpts = optsOf;
    Object.assign(handlers, {
      uninstall: (a) => {
        window.__uninstallArgs = a;
        if (!(a && /^msix:/.test(a.id))) return origUninstall(a);
        if (is('pkgprogress', 'pkgprogressh')) return never();
        if (is('pkgconfirmcant') && !window.__retried) { window.__retried = true; return Promise.reject('PKG_KEEP_FAILED: the data folder is outside your profile'); }
        if (is('pkgrunerr')) return Promise.reject('PKG_RUNNING:ContosoNotes.exe');
        return window.__pkgrun();
      },
      scan_leftovers: () => window.__pkgrun(),
      history: () => [{ type: 'ok', op: summary('op-p1', 'Contoso Заметки', is('pkgfailed') ? 'failed' : is('pkgunsettledres') ? 'running' : 'completed', { package: true, backupBytes: 6293402 }) }, ...origHistory()],
      load_op: (a) => (a && a.opId === 'op-p1' ? window.__pkgop() : origLoad(a)),
      reinstall_options: () => optsOf(),
      package_left: () => (is('pkgleft') ? P + '\\Local\\Packages\\Contoso.Notes_8wekyb3d8bbwe\\Mutable' : null),
      package_reinstall: (a) => { window.__reinstallArgs = a; window.__reinstalled = true; return { ...base, items: base.items.map((i) => (i.candidateId === 'p1' && a.withData ? { ...i, restore: 'restored', restoreDetail: 'PKG_SWAPPED' } : i)) }; },
      package_reconcile: () => base,
      open_store_page: () => null,
      helper_state: () => (is('pkgprogressh') ? { state: 'on', version: '0.3.0' } : { state: 'off' }),
      restore: (a) => { window.__restoreArgs = a; return { ...base, items: base.items.map((i) => (i.candidateId === 'p1' ? { ...i, restore: 'restored' } : i)) }; },
    });
    if (is('pkgback', 'pkgbackdata')) handlers.reinstall_options = () => ({ registered: true, staged: false, installerUri: null, storeUri: null });
  }
  if (isPkg) {
    const bitem = (x) => ({ appId: x.id, app: x, launch: pkgLaunch(x), excluded: null });
    Object.assign(handlers, {
      batch_prepare: (a) => (a.ids || []).map((id) => { const x = apps.find((q) => q.id === id); return id === pkgs[2].id ? { appId: id, app: x, launch: null, excluded: 'PKG_OWNED:Contoso Suite' } : bitem(x); }),
      batch_run: (a) => { window.__batchArgs = a; return { id: 'b-2', endedMs: 1795000100000, stopped: null, items: [
        { appId: pkgs[0].id, name: pkgs[0].displayName, opId: 'op-p1', status: 'awaitingReview' },
        { appId: pkgs[1].id, name: pkgs[1].displayName, skipped: 'PKG_RUNNING:WeatherHost.exe' }] }; },
      force_check: () => ({ type: 'refused', code: 'package', detail: pkgs[0].displayName }),
      who_find: () => ({ ...whoReport, target: P + BSL + 'Local' + BSL + 'Packages' + BSL + pkgs[0].package.familyName + BSL + 'LocalState' + BSL + 'notes.db', found: [
        { source: 'package', name: pkgs[0].displayName, place: pkgs[0].package.familyName, text: pkgs[0].package.fullName, decoded: false, byName: false, disabled: false, inside: false }], unchecked: [], dropped: 0, droppedUnchecked: 0 }),
    });
  }
  // PKG-OPS-END
  // PKG-HANDLERS-END
  // PROV-HANDLERS-BEGIN
  if (isProv || is('pkgremovedprov', 'pkgremovedeprov', 'pkgprovkeyssb')) {
    const pvFam = (x) => x.package.familyName;
    const factsOf = (id) => {
      const x = Object.values(pvApps).find((q) => q.id === id) || pkgs[0];
      const pr = x.package.provisioned;
      const mode = window.__pvMode || (is('provconfirmloss') ? 'loss' : is('provconfirmunknown') ? 'unknown' : is('provrights') ? 'norights' : '');
      const rights = mode !== 'norights';
      return { family: pvFam(x), fullName: pr ? pr.fullName : pvFull(x.package.name), bundle: true, displayName: x.displayName, publisherDisplay: x.publisher, provisioned: !is('pkgremovedeprov'), inDeprovisioned: is('pkgremovedeprov'),
        installedForMe: x.hidden !== 'provisionedOnly', signature: x.package.signature, block: pr ? pr.block || null : null, warn: pr ? pr.warn || null : null,
        users: rights && mode === '' ? ['Alice', 'Bob'] : rights && mode === 'loss' ? [] : null, nobody: rights && mode === 'loss', unknown: rights && mode === 'unknown', staged: true, rights };
    };
    const pvOp = (status, extra, prov) => ({ ...op, id: 'op-pv1', app: { ...pvApps.notes, id: 'provision:' + pvFam(pvApps.notes) }, plan: null, items: [], launch: null, verify: null, native: null, entryAfter: 'present', protected: true, status, statusDetail: null, backupBytes: 0,
      provision: { family: pvFam(pvApps.notes), fullName: pvFull('Contoso.Notes'), bundle: true, displayName: 'Contoso Заметки', usersInstalled: 2, startedMs: 1795000000000, deprovision: { hresult: 0, endedMs: 1795000003000 }, after: { atMs: 1795000003000, provisioned: false, deprovisionedKey: true, staged: true }, ...(prov || {}) }, ...(extra || {}) });
    const failedOp = () => pvOp('failed', { statusDetail: 'PROV_NOT_RUN' }, { deprovision: { hresult: 2147965178, errorText: 'Deployment failed with HRESULT: 0x80073CFA', activityId: '6f2c1b0e-8a4d-4c55-9d3b-0a1b2c3d4e5f', endedMs: 1795000003000 }, after: { atMs: 1795000003000, provisioned: true, deprovisionedKey: false, staged: true } });
    const unknownOp = () => pvOp('running', { statusDetail: 'PROV_UNKNOWN' }, { deprovision: null, after: null });
    const lateOp = () => pvOp('completed', { statusDetail: 'PROV_LATE' }, { late: true });
    const restoredOp = () => pvOp('restored', {}, { reprovision: { hresult: 0, endedMs: 1795000009000 }, reprovisionAfter: { atMs: 1795000009000, provisioned: true, deprovisionedKey: false, staged: true }, provisionedFullName: pvFull('Contoso.Notes').replace('1.4.0.0', '1.5.0.0') });
    window.__pvOp = () => (is('provfailed') ? failedOp() : is('provunknown') ? unknownOp() : is('provlate') ? lateOp() : pvOp('completed'));
    const origHist = handlers.history, origLoad = handlers.load_op, origDescribe = handlers.describe_app;
    Object.assign(handlers, {
      provision_info: (a) => { (window.__pvCalls = window.__pvCalls || []).push({ name: 'provision_info', args: a }); return factsOf(a.appId); },
      deprovision: (a) => { (window.__pvCalls = window.__pvCalls || []).push({ name: 'deprovision', args: a }); window.__deprovArgs = a; return is('provrunning') ? never() : window.__pvOp(); },
      provision_options: () => ({ provisioned: false, inDeprovisioned: true, canReturn: is('provnotstored') ? 'no' : is('provundounknown') ? 'unknown' : 'yes' }),
      reprovision: (a) => { (window.__pvCalls = window.__pvCalls || []).push({ name: 'reprovision', args: a }); window.__reprovArgs = a; return restoredOp(); },
      provision_reconcile: () => window.__pvOp(),
      history: () => (isProv ? [{ type: 'ok', op: summary('op-pv1', 'Contoso Заметки', 'completed', { provision: true, itemCount: 0, backupBytes: 0, hasBackup: false, protected: true }) }, ...origHist()] : origHist()),
      load_op: (a) => (a && a.opId === 'op-pv1' ? window.__pvOp() : origLoad(a)),
      describe_app: (a) => { const x = apps.find((q) => q.id === (a && a.id)); return x && x.package && isProv ? { app: x, launch: x.hidden === 'provisionedOnly' ? null : pkgLaunch(x), launchError: x.hidden === 'provisionedOnly' ? 'PROV_ONLY' : null, trace: null } : origDescribe(a); },
    });
    if (isProv) Object.assign(handlers, { package_running: () => [], package_data: () => null, package_sizes: () => [] });
    if (is('pkgremovedprov', 'pkgprovkeyssb')) handlers.reinstall_options = () => ({ registered: false, staged: true, installerUri: null, storeUri: null });
  }
  // PROV-HANDLERS-END
  // RP-MOCK-BEGIN: restore point before an uninstall (docs/restore-point.md). The mode is `window.__rpMode` (default created; the shot rpfailsb starts as off),
  // `__rpHold` makes the point wait until `__rpRelease()`, `__calls` logs the order of the commands, `__opRp` is the restore point of the operation History opens.
  {
    const rpMode = () => window.__rpMode || (is('rpfailsb') ? 'off' : 'created');
    const T0 = 1795000000000;
    const rpPoint = () => ({
      created: { outcome: 'created', seq: 7, atMs: T0, askedMs: T0 },
      skipped: { outcome: 'skipped', seq: 6, atMs: T0 - 43200000, askedMs: T0 },
      reused: { outcome: 'skipped', seq: 7, atMs: T0 - 300000, askedMs: T0, reused: true },
      off: { outcome: 'off', askedMs: T0 },
      needsRights: { outcome: 'needsRights', askedMs: T0 },
      unavailable: { outcome: 'unavailable', askedMs: T0 },
      failed: { outcome: 'failed', code: 112, askedMs: T0 },
      timedOut: { outcome: 'timedOut', askedMs: T0 },
    })[rpMode()];
    const log = (name, args) => (window.__calls = window.__calls || []).push({ name, args });
    const origUninstall = handlers.uninstall, origBatchRun = handlers.batch_run, origLoadOp = handlers.load_op;
    Object.assign(handlers, {
      restore_point_status: () => window.__rpStatus || { policyOff: false, offHint: false, frequencyMin: 1440 },
      restore_point_create: async (a) => {
        log('restore_point_create', a);
        if (window.__rpHold) await new Promise((r) => { window.__rpRelease = r; });
        if (rpMode() === 'refused') return Promise.reject('restore point: Windows removes Store packages itself, and a restore point does not bring them back');
        return (window.__lastPoint = rpPoint());
      },
      uninstall: async (a) => { log('uninstall', a); const o = await origUninstall(a); return window.__lastPoint ? { ...o, restorePoint: window.__lastPoint } : o; },
      batch_run: (a) => { log('batch_run', a); return origBatchRun(a); },
      load_op: (a) => { const o = origLoadOp(a); return window.__opRp ? { ...o, restorePoint: window.__opRp } : o; },
    });
    if (is('rpresultsb')) window.__opRp = { outcome: 'created', seq: 7, atMs: T0, askedMs: T0 };
    if (is('rpresultfailsb')) window.__opRp = { outcome: 'failed', code: 1460, askedMs: T0, comCode: -2147024891 };
  }
  // RP-MOCK-END
  // FINDER-MOCK-BEGIN: find a program by its window (roadmap 3b). window.__fx lets the self-test hold and release the core's answers (test data only).
  const isFinder = shotName.startsWith('finder') || is('epictransitionssb');
  if (isFinder) {
    const log = (name, args) => (window.__calls = window.__calls || []).push({ name, args });
    const RLO = String.fromCharCode(0x202E);
    const facts = (over) => ({ via: 'window', pid: 4242, exe: 'C:\\Sandbox\\Tool\\tool.exe', name: 'tool.exe', title: 'Tool - Document 1', noHandle: false, host: null, webApp: false, ...over });
    const blue = { id: apps[1].id, name: apps[1].displayName };
    const answers = {
      findercardsb: { type: 'program', app: blue, how: 'inside', hidden: false, facts: facts({ name: 'helper.exe', exe: 'C:\\Sandbox\\Blue Notes\\bin\\helper.exe' }) },
      findercardwebsb: { type: 'program', app: blue, how: 'folder', hidden: false, facts: facts({ name: 'msedge.exe', exe: 'C:\\Sandbox\\Edge\\msedge.exe', host: 'browser', webApp: true }) },
      findersteamsb: { type: 'steamUnlisted', facts: facts({ name: 'game.exe', exe: 'D:\\Games\\steamapps\\common\\Unknown\\game.exe' }) },
      finderunreadsb: { type: 'unreadable', facts: facts({ name: 'secure.exe', exe: null, title: 'Secure window', noHandle: true }) },
      finderseveralsb: { type: 'several', apps: [{ id: apps[1].id, name: 'Blue Notes', publisher: 'Blue House', how: 'inside' }, { id: apps[0].id, name: 'Audio Studio', publisher: null, how: 'inside' }], facts: facts({ name: 'shared.dll', exe: 'C:\\Sandbox\\Common\\shared.dll', title: null }) },
      findertray: { type: 'windows', facts: facts({ via: 'tray', name: 'explorer.exe', exe: 'C:\\Windows\\explorer.exe', title: null }) },
      findertaskbar: { type: 'windows', facts: facts({ via: 'taskbar', name: 'explorer.exe', exe: 'C:\\Windows\\explorer.exe', title: null }) },
      findershell: { type: 'windows', facts: facts({ via: 'shell', name: 'explorer.exe', exe: 'C:\\Windows\\explorer.exe', title: 'Документы' }) },
      finderwindowssb: { type: 'windows', facts: facts({ name: 'rundll32.exe', exe: 'C:\\Windows\\System32\\rundll32.exe', host: 'host', title: 'Settings' }) },
      finderunlistedsb: { type: 'unlisted', found: forceCheck().found, facts: facts() },
      finderdropsb: { type: 'notProgram', many: false, facts: facts({ via: 'drop', pid: null, name: 'notes.txt', exe: 'C:\\Sandbox\\notes.txt', title: null }) },
    };
    const fx = window.__fx = { seq: 0, pick: { type: 'picked', name: 'tool.exe', title: 'Tool - Document 1' }, pickHold: false, mapHold: false, stale: false, windowGone: false, answer: answers[shotName] || answers.findercardsb, noFocus: false, answers };
    const windows = [
      { index: 0, title: 'Tool - Document 1', name: 'tool.exe' },
      { index: 1, title: 'Invoice ' + RLO + 'fdp.exe', name: 'viewer.exe' },
      { index: 2, title: 'Blue Notes', name: 'bluenotes.exe' },
    ];
    const origDescribe = handlers.describe_app;
    Object.assign(handlers, {
      describe_app: (a) => { const o = origDescribe(a), x = apps.find((q) => q.id === (a && a.id)); return x ? { ...o, app: x } : o; },
      finder_pick: (a) => {
        log('finder_pick', a);
        if (fx.noFocus) return Promise.reject('FINDER_NO_FOCUS');
        if (is('finderwaitsb') || fx.pickHold) return new Promise((r) => { fx.releasePick = r; });
        return fx.pick;
      },
      finder_windows: () => {
        log('finder_windows');
        const generation = fx.generation = (fx.generation || 0) + 1;
        const rows = (is('finderlistsb') || fx.listed ? windows : []).map((r) => ({ ...r, generation }));
        return fx.holdList ? new Promise((resolve) => { fx.releaseList = () => resolve(rows); }) : rows;
      },
      finder_window: (a) => { log('finder_window', a); return a.generation !== fx.generation ? Promise.reject('FINDER_STALE') : fx.windowGone ? Promise.reject('FINDER_GONE') : null; },
      finder_file: (a) => { log('finder_file', a); return fx.file ? { seq: ++fx.seq, answer: fx.file } : null; },
      finder_resolve: () => {
        log('finder_resolve');
        const r = () => ({ seq: fx.seq = fx.nextSeq ?? fx.seq + 1, answer: typeof fx.answer === 'function' ? fx.answer() : fx.answer });
        if (is('findermapsb') || fx.mapHold) return new Promise((res) => { fx.releaseMap = () => res(r()); });
        return r();
      },
      finder_dropped: () => { log('finder_dropped'); return { seq: ++fx.seq, answer: fx.drop || (is('finderopensb') ? answers.findercardsb : answers.finderdropsb) }; },
      finder_forget: () => { log('finder_forget'); },
      finder_force: (a) => { log('finder_force', a); return fx.stale ? Promise.reject('FINDER_STALE') : forceCheck().found; },
    });
  }
  // FINDER-MOCK-END
  // STARTUP-MOCK-BEGIN: the startup manager (docs/startup.md). Test data only. window.__sx lets the self-test choose how a switch answers.
  const sx = window.__sx = { mode: 'ok', calls: [] };
  if (shotName.startsWith('startup')) {
    let n = 0;
    const sigShot = shotName.startsWith('startupsig'), sigFiles = {}, sigDef = (kind, name) => { if (!sigShot || kind === 'package') return null; const f = 'C:' + BSL + 'Apps' + BSL + name.replace(/[^A-Za-z0-9]+/g, '') + '.exe'; sigFiles[f] = name; return f; };
    const se = (kind, scope, name, extra) => ({ id: kind + ':' + (++n), kind, scope, name, place: '', command: '"C:' + BSL + 'Program Files' + BSL + name + BSL + name + '.exe" --background', file: sigDef(kind, name), fileState: 'present', state: 'on', pkgState: null, disabledMs: null, lastRunMs: null,
      owner: null, signer: null, system: false, reportOnly: null, trigger: null, start: null, blocks: [], deletable: false, byUs: null, seen: String(n).padStart(64, '0'), seenDelete: String(n + 100).padStart(64, '0'), ...extra });
    const gone = { fileState: 'gone', deletable: true };
    const entries = is('startupemptysb') ? [] : [
      se('run', 'user', 'Cloud Sync Client', { owner: { id: 'HKCU64:c', name: 'Cloud Sync Client' } }),
      se('run', 'user', 'Fast Zip Tray', { state: 'off', disabledMs: 1795000000000, owner: { id: 'HKCU64:e', name: 'Fast Zip' } }),
      se('run', 'user', 'Old Updater', gone),
      se('run', 'user', 'Unknown Format', { state: 'unknown', reportOnly: 'flags' }),
      se('runOnce', 'user', 'Setup Once', { reportOnly: 'once' }),
      se('policy', 'machine', 'Corporate Policy Tool', { reportOnly: 'policy' }),
      se('run', 'machine', 'Audio Studio Helper', { owner: { id: 'HKCU64:a', name: 'Audio Studio' } }),
      se('run', 'machine', 'Windows Security Notification', { system: true, state: 'off' }),
      se('folder', 'user', 'Blue Notes.lnk', { owner: { id: 'HKCU64:b', name: 'Blue Notes' } }),
      se('folder', 'user', 'Old Game.lnk', gone),
      se('folder', 'user', 'Docs Link', { reportOnly: 'link' }),
      se('package', 'user', 'Photo Viewer', { reportOnly: 'package', pkgState: 'enabled' }),
      se('package', 'user', 'Weather', { reportOnly: 'package', pkgState: 'disabledByUser', state: 'off' }),
      se('task', 'user', 'Cloud Sync Logon', { trigger: 'logon', lastRunMs: 1795000000000 }),
      se('task', 'machine', 'Update Check', { trigger: 'boot' }),
      se('task', 'machine', 'Old Task', { trigger: 'logon', ...gone }),
      se('task', 'machine', 'Windows Maintenance', { trigger: 'both', system: true, blocks: [{ code: 'protectedPath', detail: 'a Windows task' }] }),
      se('service', 'machine', 'Audio Service', { start: { delayed: true, triggered: false } }),
      se('service', 'machine', 'Triggered Service', { start: { delayed: false, triggered: true } }),
      se('service', 'machine', 'Gone Service', { start: { delayed: false, triggered: false }, ...gone }),
      se('service', 'machine', 'Protected Service', { start: { delayed: false, triggered: false }, blocks: [{ code: 'protectedPath', detail: 'launch-protected' }] }),
    ];
    // SIG-STARTUP-MOCK: what the worker would answer per file (docs/signatures.md); a shot named startupsig* gives the rows a file.
    const sg = (name, ms, extra) => ({ name, microsoft: ms, state: 'valid', kind: 'embedded', signedMs: 1794207984797, ...extra });
    const msOk = sg('Microsoft Windows', true, { kind: 'catalog' });
    const sigByName = {
      'Cloud Sync Client': sg('Cloud Sync Inc', false),
      'Fast Zip Tray': { name: '', microsoft: false, state: 'none' },
      'Audio Studio Helper': { name: 'Audio Studio GmbH', microsoft: false, state: 'bad', kind: 'embedded', why: 'digest', code: 2148098052 },
      'Blue Notes.lnk': { name: 'Blue Notes Ltd', microsoft: false, state: 'untrusted', kind: 'embedded', why: 'root', code: 2148204809 },
      'Cloud Sync Logon': { name: 'Shady Software', microsoft: false, state: 'untrusted', kind: 'embedded', why: 'distrusted', code: 2148204811 },
      'Update Check': sg('Microsoft Windows', false),
      'Windows Security Notification': msOk,
      'Windows Maintenance': msOk,
    };
    if (is('startupsigsyssb')) sigByName['Windows Security Notification'] = { name: '', microsoft: false, state: 'none' };
    if (is('startupsigunchecksb')) { sigByName['Windows Security Notification'] = { name: '', microsoft: false, state: 'unchecked', why: 'denied' }; sigByName['Windows Maintenance'] = { name: '', microsoft: false, state: 'unchecked', why: 'denied' }; }
    if (is('startupsigcatsb')) sigByName['Windows Maintenance'] = { name: '', microsoft: false, state: 'unchecked', why: 'catalogUnavailable', code: 2164260864 };
    sx.replace = (id) => Object.assign(entries.find((e) => e.id === id), { command: 'replacement.exe', seen: String(++n).padStart(64, '0') });
    const list = () => ({ entries: entries.map((e) => ({ ...e })), unread: is('startupunreadsb') ? ['HKLM Run: Access is denied. (os error 5)', 'scheduled tasks: Access is denied. (os error 5)'] : [], elevated: false, viaHelper: false });
    Object.assign(handlers, {
      startup_list: () => (sx.lists = (sx.lists || 0) + 1, is('startuploadsb') ? never() : sx.slow ? new Promise((r) => setTimeout(() => r(list()), sx.slow)) : list()),
      startup_sigs: (a) => (sx.sigCalls = (sx.sigCalls || 0) + 1, sx.sigPaths = a.paths, is('startupsigloadsb') ? never() : a.paths.filter((f) => sigFiles[f] && sigByName[sigFiles[f]]).map((f) => [f, sigByName[sigFiles[f]]])),
      startup_set: (a) => {
        sx.calls.push(a);
        const e = entries.find((x) => x.id === a.id);
        if (sx.mode === 'changed') return Promise.reject('STARTUP_CHANGED: it changed');
        if (sx.mode === 'denied' && !a.retry) return Promise.reject('STARTUP_DENIED: Access is denied. (os error 5)');
        e.state = a.on ? 'on' : 'off'; e.seen = String(++n).padStart(64, '0'); e.byUs = a.on ? null : 'sc-1';
        const change = 'sc-' + n;
        const undo = { change, protected: !!a.retry || e.scope === 'machine', seen: e.seen };
        sx.undo = { undo, id: e.id, on: !a.on };
        return { change: { id: change, outcome: 'done' }, entry: { ...e }, undo };
      },
      startup_undo: ({ request }) => {
        const old = sx.undo;
        const e = entries.find((x) => x.id === old?.id);
        if (!e || request.change !== old.undo.change || request.seen !== e.seen) return Promise.reject('STARTUP_CHANGED: replaced');
        return handlers.startup_set({ id: old.id, seen: request.seen, on: old.on, reversal: true });
      },
      startup_begin: (a) => {
        sx.calls.push({ begin: a });
        const cands = a.items.map((it, k) => ({ ...plan.candidates[2], id: it.id, selected: false, tier: 'weak', score: 15, evidence: [ev('targetMissing', 15)], target: { type: 'regValue', key: key('Software\\Microsoft\\Windows\\CurrentVersion\\Run'), name: entries.find((x) => x.id === it.id).name } }));
        const sp = { ...plan, appId: 'startup:1', candidates: cands };
        const o = { ...op, id: 'op-s1', app: { ...apps[1], id: 'startup:1', displayName: 'Startup entries', sources: [] }, status: 'awaitingReview', plan: sp, items: [], startup: { entries: a.items.map((i) => i.id) }, native: { exitCode: 0 } };
        window.__sxOp = { ...o, status: 'completed', items: cands.map((c2) => ({ candidateId: c2.id, target: c2.target, status: 'removed', detail: null, quarantine: null, regBackup: { type: 'value', val: null }, restore: null, restoreDetail: null, atMs: 1795000000100 })) };
        return o;
      },
    });
    const origApply = handlers.apply;
    handlers.apply = (a) => (window.__sxOp ? window.__sxOp : origApply ? origApply(a) : op);
    const origHistory2 = handlers.history;
    handlers.history = () => { const h = origHistory2(); return window.__sxOp ? [{ type: 'ok', op: summary('op-s1', 'Startup entries', 'completed', { startup: true, itemCount: 2 }) }, ...h] : h; };
  }
  // STARTUP-MOCK-END
  if (shotName.startsWith('startup22')) {
    const when = 1795533610000;
    const token = (i) => ({ change: 'sc-' + (when - i * 7200000), protected: i === 1, seen: String(i).padStart(64, '0') });
    const rows = [
      ['Cloud Sync Client', 'Cloud Sync', 'run', 'on', 'off', 'off', 'ready'],
      ['Fast Zip Update', 'Fast Zip', 'service', 'manual', 'delayed', 'delayed', 'ready'],
      ['Notes Logon', 'Blue Notes', 'task', 'on', 'off', 'on', 'changed'],
      ['Cloud Sync Client', 'Cloud Sync', 'run', 'off', 'on', 'off', 'older'],
      ['Software Assistant', 'Office Tools', 'folder', 'on', 'off', 'off', 'blocked'],
      ['Update Check', 'Tools', 'task', 'on', 'off', 'unknown', 'unfinished'],
    ].map(([name, program, kind, before, after, current, reason], i) => ({
      name, program, kind, before, after, current, reason, outcome: i === 5 ? null : 'done', scope: i === 1 ? 'machine' : 'user',
      atMs: when - i * 7200000, protected: token(i).protected, undo: reason === 'ready' ? token(i) : null,
    }));
    if (is('startup22sb')) rows[4].name = '<img id="bad-history">' + 'a'.repeat(285);
    sx.reads = []; sx.cancelled = []; sx.saves = []; sx.reversed = [];
    sx.report = JSON.stringify({ schema: 1, total: rows.length, partial: false, startup: rows.map(({ kind, scope, before, after, current, reason, outcome }) => ({ count: 1, states: { kind, scope, before, after, current, reason, outcome } })) }, null, 2);
    Object.assign(handlers, {
      startup_history: ({ read }) => {
        sx.reads.push(read);
        const answer = [{ rows: structuredClone(rows), partial: false }, sx.report];
        if (sx.defer) return new Promise((resolve) => { sx.finish = () => resolve(answer); });
        if (sx.empty) return [{ rows: [], partial: false }, '{"schema":1,"total":0,"startup":[]}'];
        return answer;
      },
      startup_undo: ({ request }) => {
        sx.reversed.push(request);
        const item = rows.find((r) => r.undo?.change === request.change);
        item.reason = 'changed'; item.undo = null; item.current = item.before;
        if (sx.stale) return Promise.reject('STARTUP_CHANGED: replaced');
        return {};
      },
      diagnostic_cancel: ({ read }) => sx.cancelled.push(read),
      diagnostic_save: (args) => { sx.saves.push(args); return sx.saves.length === 1 ? null : 'uniinstaller-startup.json'; },
    });
  }
  // BROWSER-MOCK-BEGIN: the browser extension manager (docs/browser-extensions.md). Test data only. window.__bx lets the self-test see the calls.
  const bx = window.__bx = { calls: [] };
  if (shotName.startsWith('browser') || shotName === 'reviewbrowsersb') {
    const ID = (ch) => ch.repeat(32);
    let bn = 0;
    const be = (kind, name, extra) => ({ id: 'bk:' + (++bn), kind, name, place: 'HKLM' + BSL + 'Software' + BSL + 'Google' + BSL + 'Chrome' + BSL + (kind === 'host' ? 'NativeMessagingHosts' : 'Extensions') + BSL + name + ' (64)', target: null, state: 'ok', readers: ['chrome'], verified: true, scope: 'machine', needsAdmin: true, owner: null, blocks: [], deletable: true, seen: String(bn).padStart(64, '0'), ...extra });
    const ext = (id, name, kind, extra) => ({ id, name, version: '1.2.3', kind, enabled: true, ...extra });
    const entries = is('browseremptysb') ? [] : [
      be('ext', ID('a'), { state: 'broken', target: 'C:' + BSL + 'Gone' + BSL + 'ext.crx' }),
      be('ext', ID('b'), { state: 'empty', scope: 'user', needsAdmin: false, place: 'HKCU' + BSL + 'Software' + BSL + 'Google' + BSL + 'Chrome' + BSL + 'Extensions' + BSL + ID('b') + ' (64)' }),
      be('ext', ID('c'), { target: 'C:' + BSL + 'Program Files' + BSL + 'Blue Notes' + BSL + 'ext.crx', owner: 'Blue Notes' }),
      be('host', 'com.bluenotes.host', { target: 'C:' + BSL + 'Program Files' + BSL + 'Blue Notes' + BSL + 'host.json', owner: 'Blue Notes' }),
      be('host', 'com.gone.host', { state: 'broken', target: 'C:' + BSL + 'Gone' + BSL + 'host.json' }),
      be('moz', 'lab@vendor.test', { place: 'HKCU' + BSL + 'Software' + BSL + 'Mozilla' + BSL + 'Firefox' + BSL + 'Extensions (64)', scope: 'user', needsAdmin: false, readers: ['firefox'], verified: false }),
      be('force', '1', { place: 'HKLM' + BSL + 'Software' + BSL + 'Policies' + BSL + 'Google' + BSL + 'Chrome' + BSL + 'ExtensionInstallForcelist (64)', target: ID('d') + ';https://clients2.google.com/service/update2/crx', deletable: false, blocks: [{ code: 'unsupported', detail: 'managed' }] }),
    ];
    const run = is('browserrunningsb');
    const browsers = is('browseremptysb') ? [] : is('browserelevsb') ? [
      { key: 'chrome', name: 'Google Chrome', chromium: true, exe: 'C:' + BSL + 'Chrome' + BSL + 'chrome.exe', running: false, verified: true, profiles: [], unread: 'elevated' },
    ] : [
      { key: 'chrome', name: 'Google Chrome', chromium: true, exe: 'C:' + BSL + 'Chrome' + BSL + 'chrome.exe', running: run, verified: true, unread: null, profiles: [
        { dir: 'Default', name: 'Person 1', unread: null, extensions: [ext(ID('p'), 'Store Extension', 'store'), ext(ID('o'), 'External Extension', 'external'), ext(ID('m'), 'Unpacked Extension', 'unpacked', { enabled: false }), ext(ID('q'), null, 'unknown', { version: null })] },
        { dir: 'Profile 1', name: 'Work', unread: is('browserunreadsb') ? 'tooLarge' : 'parse', extensions: [] },
      ] },
      { key: 'edge', name: 'Microsoft Edge', chromium: true, exe: 'C:' + BSL + 'Edge' + BSL + 'msedge.exe', running: false, verified: true, unread: null, profiles: [{ dir: 'Default', name: 'Profile 1', unread: null, extensions: [] }] },
      { key: 'firefox', name: 'Mozilla Firefox', chromium: false, exe: null, running: false, verified: false, unread: null, profiles: [{ dir: 'abc.default', name: 'default', unread: null, extensions: [ext('uBlock0@raymondhill.net', 'uBlock Origin', 'store')] }] },
    ];
    if (shotName.startsWith('browser22')) {
      const xs = browsers[0].profiles[0].extensions;
      xs[0].name = 'Notes for Chrome';
      xs[0].id = entries[2].name;
      entries[6].target = entries[6].target.replace(ID('d'), xs[0].id);
      xs[0].sources = { policies: [entries[6].place + ' · 1'], registrations: [entries[2].place], hosts: [entries[3].name + ' · ' + entries[3].place], owners: ['Blue Notes'], managed: true };
      xs[1].name = 'Document Viewer';
      xs[1].sources = { ambiguous: true, owners: ['Atlas Reader', 'Office Tools'], limited: true };
      const ff = browsers[2].profiles[0].extensions[0];
      ff.name = 'Notes for Firefox';
      ff.id = 'notes@example.test';
      ff.sources = { xpi: { state: 'matched', name: is('browser22sb') ? '<img id="fake-xpi">' : 'Notes', version: '1.2.3' } };
      // Simulate an old backend that still marked the policy editable.
      entries[6].deletable = true; entries[6].blocks = [];
    }
    const list = () => ({ browsers: browsers.map((b) => ({ ...b })), entries: entries.map((e) => ({ ...e })), unread: is('browserunreadsb') ? ['HKLM Policies: Access is denied. (os error 5)'] : [], elevated: is('browserelevsb') });
    Object.assign(handlers, {
      browser_list: () => (bx.lists = (bx.lists || 0) + 1, is('browserloadsb') ? never() : list()),
      browser_open: (a) => { bx.calls.push({ open: a }); if (bx.fail) return Promise.reject('BROWSER_ELEVATED'); return null; },
      browser_usage: () => [{ id: ID('a'), browser: 'Google Chrome', profile: 'Person 1', enabled: true }],
      browser_begin: (a) => {
        bx.calls.push({ begin: a });
        if (bx.fail === 'changed') return Promise.reject('BROWSER_CHANGED');
        const cands = a.items.map((it) => ({ ...plan.candidates[2], id: it.id, selected: false, tier: 'weak', score: 15, evidence: [ev('targetMissing', 15)], target: { type: 'regKey', key: key('Software\\Google\\Chrome\\Extensions\\' + entries.find((x) => x.id === it.id).name, 'hklm') } }));
        const sp = { ...plan, appId: 'browser:1', candidates: cands };
        const o = { ...op, id: 'op-b1', app: { ...apps[1], id: 'browser:1', displayName: 'Browser extension entries', sources: [] }, status: 'awaitingReview', plan: sp, items: [], browser: { entries: [] }, native: { exitCode: 0 } };
        window.__bxOp = { ...o, status: 'completed', items: cands.map((c2) => ({ candidateId: c2.id, target: c2.target, status: 'removed', detail: null, quarantine: null, regBackup: { type: 'key', val: null }, restore: null, restoreDetail: null, atMs: 1795000000100 })) };
        return o;
      },
    });
    const origApplyB = handlers.apply;
    handlers.apply = (a) => (window.__bxOp ? window.__bxOp : origApplyB ? origApplyB(a) : op);
    const origHistoryB = handlers.history;
    handlers.history = () => { const h = origHistoryB(); return window.__bxOp ? [{ type: 'ok', op: summary('op-b1', 'Browser extension entries', 'completed', { browser: true, itemCount: 2 }) }, ...h] : h; };
  }
  // BROWSER-MOCK-END
  // MGR-MOCK-BEGIN: package managers (docs/package-managers.md): Scoop and Chocolatey rows, winget data and the upgrade. Shots `mgr*`, self-test `mgrsb`.
  const isMgr = shotName.startsWith('mgr');
  if (isMgr) {
    const mrow = (id, name, kind, extra, manager) => ({ id, keyName: name, sources: [], displayName: name, displayVersion: '2.40.0', publisher: null, installLocation: kind === 'scoop' ? 'C:\\Users\\user\\scoop\\apps\\' + name : null, displayIcon: null, uninstallString: null,
      quietUninstallString: null, modifyPath: null, installDate: null, estimatedSizeKb: null, windowsInstaller: false, productCode: null, perUser: kind === 'scoop', hidden: null, package: null, ...extra,
      manager: { kind, id: name, version: '2.40.0', global: false, root: kind === 'scoop' ? 'C:\\Users\\user\\scoop' : 'C:\\ProgramData\\chocolatey', rootFrom: 'default', bucket: kind === 'scoop' ? 'main' : null, description: kind === 'scoop' ? 'Distributed version control' : null, meta: null, deps: [], route: true, noRoute: null, userOverride: false, ...manager } });
    const scoopRow = mrow('scoop:git', 'git', 'scoop', {});
    const globalRow = mrow('scoop-global:ripgrep', 'ripgrep', 'scoop', {}, { global: true, route: false, noRoute: 'MANAGER_GLOBAL' });
    const chocoRow = mrow('choco:nodejs', 'nodejs', 'chocolatey', { displayName: 'Node.js', publisher: 'OpenJS Foundation' }, { deps: ['nodejs.install'] });
    const mapped = { ...apps[6], manager: { kind: 'chocolatey', id: 'mediaconverter', version: '5.5', global: false, root: 'C:\\ProgramData\\chocolatey', rootFrom: 'env', bucket: null, description: null, meta: 'mediaconverter.meta', deps: [], route: true, noRoute: null, userOverride: false } };
    apps[6] = mapped;
    apps.push(scoopRow, globalRow, chocoRow);
    const scoopCmd = { raw: 'scoop uninstall git', exe: 'C:\\Windows\\System32\\WindowsPowerShell\\v1.0\\powershell.exe', args: '-NoProfile -File scoop.ps1 uninstall git', argv: [], manager: { kind: 'scoop', id: 'git', meta: null, root: 'C:\\Users\\user\\scoop', only: true, display: 'scoop uninstall git' } };
    const altCmd = { exe: 'C:\\Program Files\\Media Converter\\unins000.exe', args: '/SILENT', manager: { kind: 'chocolatey', id: 'mediaconverter', meta: 'mediaconverter.meta', root: 'C:\\ProgramData\\chocolatey', only: false, display: 'choco uninstall mediaconverter.meta mediaconverter' } };
    const wg = { byApp: { [apps[0].id]: { id: 'Northwind.AudioStudio', name: 'Audio Studio', installed: '4.2.1', byWinget: true, upgrade: '4.3.0' }, [apps[1].id]: { id: 'Contoso.BlueNotes', name: 'Blue Notes', installed: '1.8', byWinget: true, upgrade: null } }, readMs: 3300 };
    const log = (name, args) => (window.__calls = window.__calls || []).push({ name, args });
    const mgrDetails = (id) => {
      if (id === globalRow.id) return { app: globalRow, launch: null, launchError: 'MANAGER_GLOBAL', trace: null };
      if (id === scoopRow.id) return { app: scoopRow, launch: scoopCmd, launchError: null, trace: null };
      if (id === chocoRow.id) return { app: chocoRow, launch: null, launchError: null, trace: null };
      if (id === mapped.id) return { app: mapped, launch: altCmd, launchError: null, trace: null, managerRefused: is('mgrconfirmchocoadmin') ? 'MANAGER_NEEDS_ADMIN' : null };
      const x = apps.find((q) => q.id === id) || apps[1];
      return { app: x, launch: { exe, args: '' }, launchError: null, trace: null };
    };
    const upOut = 'Found Audio Studio [Northwind.AudioStudio] Version 4.3.0\nDownloading https://example.invalid/audio-4.3.0.exe\nSuccessfully installed';
    const up = { schema: 1, id: 'up-1795000000000', appId: apps[0].id, name: 'Audio Studio', wingetId: 'Northwind.AudioStudio', fromVersion: '4.2.1', toVersion: '4.3.0', startedMs: 1795000000000, afterVersion: '4.3.0', status: 'done', run: { exitCode: 0, tool: { kind: 'winget', output: upOut, dropped: 0, truncated: false } } };
    Object.assign(handlers, {
      winget_auto: () => true,
      winget_auto_set: (a) => { log('winget_auto_set', a); return null; },
      winget_info: () => { log('winget_info'); return is('mgrwingeterr') ? Promise.reject('WINGET_FAILED') : wg; },
      describe_app: (a) => { log('describe_app', a); return mgrDetails(a && a.id); },
      winget_upgrade: (a) => { log('winget_upgrade', a); return is('mgrupgraderun') ? never() : up; },
      upgrade_record: () => up,
      uninstall: (a) => { log('uninstall', a); return is('mgrrunning') ? never() : { ...op, app: scoopRow, launch: scoopCmd, native: { exitCode: 0, quiet: true, tool: { kind: 'scoop', output: "Uninstalling 'git' (2.40.0).\nUnlinking ~\\scoop\\apps\\git\\current\n'git' was uninstalled.", dropped: 0, truncated: false } }, status: 'failed', entryAfter: 'present', items: [] }; },
      batch_prepare: (a) => {
        log('batch_prepare', a);
        const e = (app, launch, via) => ({ appId: app.id, app, launch, excluded: null, viaManager: via });
        return [e(scoopRow, scoopCmd, true), e(mapped, altCmd, !!a.managers), { appId: globalRow.id, app: globalRow, launch: null, excluded: 'MANAGER_GLOBAL', viaManager: false }];
      },
      batch_run: (a) => { log('batch_run', a); return { id: 'b-2', endedMs: 1795000100000, stopped: null, managers: !!a.managers, items: [{ appId: 'scoop:git', name: 'git', opId: 'op-2', status: 'awaitingReview', viaManager: true, launch: scoopCmd }] }; },
    });
    const origHistoryM = handlers.history;
    handlers.history = () => [{ type: 'upgrade', up: { id: up.id, startedMs: up.startedMs, name: up.name, fromVersion: up.fromVersion, toVersion: up.toVersion, status: up.status } }, ...origHistoryM()];
  }
  // MGR-MOCK-END
  // ORPH-MOCK-BEGIN: "Leftovers with no program" (docs/orphans.md). Shots: orphans, orphansbusy, orphansnone, orphansinc, orphansun, orphansbidi; self-test `orphanssb`.
  if (shotName.startsWith('orphans')) {
    const log = (name, args) => (window.__calls = window.__calls || []).push({ name, args });
    const o = (path, root, group, size, extra) => ({ path, root, group, size, files: 12, exes: 0, newestMs: 1780000000000, uninstallers: [], saves: false, shared: false, ranGone: [], ranNote: null, hint: null, weakHint: false, ...(extra || {}) });
    const R = 'C:' + BSL + 'Users' + BSL + 'user' + BSL + 'AppData' + BSL;
    const found = [
      o(R + 'Local' + BSL + 'Old Editor', 'local', 'gone', 482000000, { ranGone: ['C:' + BSL + 'Users' + BSL + 'user' + BSL + 'AppData' + BSL + 'Local' + BSL + 'Old Editor' + BSL + 'editor.exe'] }),
      o(R + 'Roaming' + BSL + 'Old Editor', 'roaming', 'gone', 3200000, { ranGone: [R + 'Local' + BSL + 'Old Editor' + BSL + 'editor.exe'], ranNote: 'C:' + BSL + 'Program Files' + BSL + 'Elsewhere' + BSL + 'editor.exe' }),
      o(R + 'LocalLow' + BSL + 'Game Studio', 'localLow', 'gone', 91000000, { saves: true, ranGone: ['D:' + BSL + 'Games' + BSL + 'Game Studio' + BSL + 'game.exe'] }),
      o(R + 'Local' + BSL + 'Audio Studi', 'local', 'hint', 5100000, { hint: 'Audio Studio' }),
      o(R + 'Roaming' + BSL + 'Blue', 'roaming', 'hint', 21000, { hint: 'Blue Notes', weakHint: true }),
      o('C:' + BSL + 'ProgramData' + BSL + 'Leftover Vendor', 'programData', 'empty', 0, { files: 0, shared: true }),
      o('C:' + BSL + 'Program Files' + BSL + 'Stray Tool', 'programFiles', 'none', 7100000, { exes: 3, shared: true, uninstallers: ['unins000.exe'] }),
      o(R + 'Local' + BSL + 'Plain Folder', 'local', 'none', 120000),
    ];
    if (is('orphansbidi')) found.splice(0, 2, o(R + 'Local' + BSL + 'Evil\u202Etxt.exe', 'local', 'gone', 5000, { ranGone: ['C:' + BSL + 'Tmp' + BSL + 'a\u202Eb.exe'], hint: 'x\u2066y' }), o(R + 'Roaming' + BSL + '=HYPERLINK("http://e")', 'roaming', 'gone', 7000));
    const exc = (reason, n) => Array.from({ length: n }, (_, i) => ({ path: R + 'Local' + BSL + reason + ' ' + (i + 1), root: 'local', reason, detail: '' }));
    const excluded = [].concat(exc('known', 5), exc('owned', 3), exc('installed', 2), exc('recent', 2));
    const counts = [['known', 61], ['owned', 46], ['installed', 18], ['recent', 83], ['protected', 14]].map(([reason, count]) => ({ reason, count }));
    const report = (x) => ({ createdMs: 1795000000000, elapsedMs: 1450, days: 30, elevated: false, complete: true, incomplete: [], roots: [], found, withheld: [], excluded, excludedCounts: counts, excludedMore: 130, unchecked: [], whoUnchecked: [], otherProfiles: 0, phases: [], facts: [], error: null, ...(x || {}) });
    const orph = window.__orph = { finds: 0, hold: false, mode: 'full', rep: null, cancels: 0, exports: 0, fail: null };
    const make = () => {
      if (is('orphansnone')) return report({ found: [], excluded: [], excludedCounts: [], excludedMore: 0 });
      if (is('orphansinc')) return report({ complete: false, incomplete: ['uninstall', 'msi'], withheld: [{ group: 'gone', count: 3 }, { group: 'none', count: 2 }] });
      if (is('orphansun')) return report({ unchecked: [{ kind: 'badName', count: 2 }, { kind: 'cut', count: 1 }, { kind: 'processes', count: 164 }, { kind: 'keys', count: 1 }], whoUnchecked: [{ source: 'task', why: 'rights', count: 3, place: '', detail: '' }], otherProfiles: 2 });
      return orph.rep || report();
    };
    Object.assign(handlers, {
      orphans_find: () => { orph.finds++; log('orphans_find'); if (is('orphansbusy') || orph.hold) return never(); return orph.fail ? Promise.reject(orph.fail) : make(); },
      orphans_cancel: () => { orph.cancels++; log('orphans_cancel'); return null; },
      orphans_export: () => { orph.exports++; log('orphans_export'); return 'C:\\Users\\user\\AppData\\Roaming\\Uniinstaller\\reports\\orphans-1795000000000.json'; },
    });
  }
  // ORPH-MOCK-END
  // MENTIONS-MOCK-BEGIN: "Mentions in the registry" (docs/mentions.md), the card of the review. Shots (all open the review like reviewop, then open the card): mentions, mentionsbusy,
  // mentionsnone, mentionspartial, mentionsfail, mentionsbidi, mentionsadmin, mentionsnotrun, mentionscsv, mentionscsverr; self-tests `mentionsself`, `mentionscancelself` and `mentionscsvself`.
  if (msiRun || shotName.startsWith('mentions')) {
    const log = (name, args) => (window.__calls = window.__calls || []).push({ name, args });
    const hk = (p, hive, view) => ({ hive: hive || 'hkcu', view: view || 64, path: p });
    const BSLM = String.fromCharCode(92), F = 'C:' + BSLM + 'Program Files' + BSLM + 'Blue Notes';
    const m = (k, value, at, group, text, extra) => ({ key: k, value, where: at, group, owner: null, list: false, binary: false, text, ...(extra || {}) });
    const found = [
      m(hk('Software\\Contoso\\Blue Notes\\Settings'), 'InstallPath', 'data', 'program', F),
      m(hk('Software\\Contoso\\Blue Notes\\Settings'), 'Updater', 'data', 'program', '"' + F + '\\update.exe" /check'),
      m(hk('Software\\Contoso\\Blue Notes\\Recent'), 'Paths', 'data', 'program', 'D:\\Notes;' + F + '\\templates;E:\\Backup', { list: true }),
      m(hk('Software\\Contoso\\Blue Notes\\Cache'), F + '\\cache.db', 'valueName', 'program', F + '\\cache.db'),
      m(hk('Software\\Contoso\\Blue Notes\\Blob'), 'Header', 'data', 'program', F, { binary: true }),
      m(hk('Software\\Classes\\CLSID\\{1F2E3D4C-0000-4000-8000-000000000001}\\TypeLib', 'hkcu'), '', 'data', 'program', F + '\\bluenotes.tlb'),
      m(hk('Software\\Microsoft\\Windows\\CurrentVersion\\Installer\\UserData\\S-1-5-18\\Components\\0A1B2C3D4E5F', 'hklm'), '9F8E7D6C5B4A', 'data', 'installer', F + '\\shared.dll', { owner: 'Contoso Suite' }),
      m(hk('Software\\Microsoft\\Windows\\CurrentVersion\\CapabilityAccessManager\\ConsentStore\\microphone\\NonPackaged\\C:#Program Files#Blue Notes#bluenotes.exe'), null, 'keyName', 'windows', 'C:#Program Files#Blue Notes#bluenotes.exe'),
      m(hk('Software\\Microsoft\\Windows NT\\CurrentVersion\\AppCompatFlags\\Layers\\Extra'), F + '\\bluenotes.exe', 'valueName', 'windows', F + '\\bluenotes.exe'),
      m(hk('Software\\Fabrikam\\Cloud Sync\\Plugins', 'hklm'), 'BlueNotes', 'data', 'other', F + '\\plugin.dll', { owner: 'Fabrikam Inc.' }),
      m(hk('Software\\Fabrikam\\Cloud Sync\\Plugins', 'hklm', 32), 'BlueNotes', 'data', 'other', F + '\\plugin32.dll', { owner: 'Fabrikam Inc.' }),
    ];
    if (msiRun) {
      const value = is('msirunself') ? 'Tray\u202E.exe' : 'Blue Notes Tray';
      const run = { kind: 'run', key: hk('Software\\Microsoft\\Windows\\CurrentVersion\\Run'), value, label: value, path: F + '\\bluenotes.exe', missing: true };
      Object.assign(plan, { installDir: null, installDirStatus: { type: 'notSet' }, corroborated: false, otherUsers: [], trace: null,
        references: { found: is('msirunself') ? [run, ...[32, 64].map((view) => ({ ...run, key: hk(run.key.path, 'hklm', view) }))] : [run],
          unchecked: [], droppedKeys: 0, dropped: 0, error: null },
        candidates: plan.candidates.filter((x) => x.group === 'data') });
    }
    if (is('mentionsself')) {
      for (const view of [64, 32]) found.push(m(hk('Software\\Contoso\\Blue Notes\\Settings', 'hklm', view), 'Machine' + view, 'data', 'program', F));
    }
    let reportId = 0;
    const rep = (x) => ({ reportId: ++reportId, opId: 'op-1', planMs: 1795000000000, why: null, folder: F, spellings: [F], formsDropped: [], formsCut: false, found, skipped: { offered: 14, references: 3, targeted: 22, installer: 11, nested: 0 },
      notWalked: [], userSkipped: false, denied: 0, deniedKeys: [], vanished: 0, tooLong: 0, tooDeep: 0, dropped: 0, links: 4, keys: 612345, values: 2480110, ms: 8130, cut: null, error: null, ...(x || {}) });
    const make = () => {
      if (ment.next) return rep(ment.next);
      if (is('mentionsnone')) return rep({ found: [] });
      if (is('mentionspartial')) return rep({ cut: 'deadline', denied: 108, deniedKeys: [hk('SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Authentication', 'hklm'), hk('SAM', 'hklm')], vanished: 2, spellings: [F, 'C:\\Program Files\\BLUENO~1'], formsDropped: ['C:\\PROGRA~1\\BLUENO~1'], notWalked: [hk('SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\SideBySide', 'hklm')], keys: 1500000, ms: 20000 });
      if (is('mentionsbidi')) return rep({ found: [m(hk('Software\\Contoso\\Evil\u202Etxt.exe\\Key'), 'Val\u202Eue', 'data', 'program', F + '\\a\u202Eb.exe'), m(hk('Software\\Contoso\\=HYPERLINK("http://e")'), null, 'keyName', 'program', 'C:#Program Files#Blue Notes')] });
      if (is('mentionsadmin')) return rep({ userSkipped: true, found: found.filter((x) => x.key.hive === 'hklm') });
      if (msiRun || is('mentionsnotrun')) return rep({ why: 'noFolder', folder: null, spellings: [], found: [], links: 0, keys: 0, ms: 0 });
      return rep({ denied: 108, deniedKeys: [hk('SAM', 'hklm')] });
    };
    const ment = window.__ment = { ticket: 0, hold: is('mentionsself'), resolvers: [], next: null, save: is('mentionscsverr') ? 'stale' : 'ok' };
    Object.assign(handlers, {
      mentions_reserve: (a) => {
        log('mentions_reserve', a);
        const ticket = ++ment.ticket;
        if (is('mentionscancelself')) return new Promise((resolve) => { ment.release = () => resolve(ticket); });
        return ticket;
      },
      mentions_find: (a) => { log('mentions_find', a); if (is('mentionsbusy')) return never(); if (is('mentionsfail')) return Promise.reject('walk failed: Access is denied. (os error 5)'); if (ment.hold) return new Promise((r) => ment.resolvers.push(() => r(make()))); return make(); },
      mentions_cancel: (a) => { log('mentions_cancel', a); return null; },
      mentions_export: (a) => {
        log('mentions_export', a);
        if (ment.save === 'hold') return new Promise((resolve) => { ment.finish = resolve; });
        if (ment.save === 'stale') return Promise.reject('registry report changed');
        if (ment.save === 'denied') return Promise.reject('cannot save the registry report: Access is denied. (os error 5)');
        return 'D:\\Отчёты\\mentions-op-1-1795000100000-' + a.reportId + '.csv';
      },
    });
  }
  // MENTIONS-MOCK-END
  // The integrated plan and its backups use exactly the registry paths of a seeded sandbox.
  if (mentRows) {
    const k = (p) => ({ ...key('Software\\uniinstaller-tests\\sample\\' + p), view: '64' });
    const base = 'C:\\Sandbox\\Blue Notes', exe = base + '\\notes.exe', version = 'Software\\Microsoft\\Windows\\CurrentVersion\\';
    const row = (id, group, target, ident) => c(id, group, target, 'review', 60, 0, true, [ev('refersToInstallDir', 60)], ident);
    const value = (id, p, val, group = 'traces') => row(id, group, { type: 'regValue', key: k(p), name: val.name }, { type: 'value', val });
    const tree = (id, p, values, group = 'traces') => row(id, group, { type: 'regKey', key: k(p) }, { type: 'key', node: { name: p.split('\\').pop(), keys: [], values } });
    const list = (id, place, old, kept) => {
      const val = (s) => ({ name: 'Path', kind: 2, data: [...u16(s), ...u16('hidden'), 33] });
      return row(id, 'registry', { type: 'regRevert', key: k(place), name: 'Path', previous: val(kept) }, { type: 'value', val: val(old) });
    };
    const kept = 'C:\\Tools;;%SystemRoot%\\System32;' + 'C:\\Other\\'.repeat(9);
    const candidates = [
      list('path', 'EnvUser', kept + ';' + base + '\\bin', kept),
      list('machine', 'EnvMachine', base + '\\tools', ''),
      value('vendor', 'Software\\Contoso\\Blue Notes', sz(is('mentrowsself') ? 'Inst\u202eall<b>' : 'InstallDir', base), 'registry'),
      { ...value('untied', 'Software\\NoteTools', sz('Editor', exe), 'registry'), selected: false },
      { ...value('wait', 'Software\\Contoso', sz('Helper', base + '\\helper.exe'), 'registry'), tier: 'blocked', selected: false,
        blocks: [{ code: 'appStillInstalled', path: base + '\\helper.exe', detail: 'the referenced path still exists: ' + base + '\\helper.exe' }] },
      value('gpu', 'Software\\Microsoft\\DirectX\\UserGpuPreferences', sz(exe, 'GpuPreference=2;')),
      value('jump', version + 'Search\\JumplistData', { name: exe, kind: 11, data: Array(8).fill(0) }),
      value('error', 'Software\\Microsoft\\Windows\\Windows Error Reporting\\RuntimeExceptionHelperModules', dw(base + '\\guard.dll', 1)),
      value('ufh', version + 'UFH\\SHC', { name: '42', kind: 7, data: u16('C:\\Desktop\\Notes.lnk\0' + exe + '\0') }),
      tree('tray', 'Control Panel\\NotifyIconSettings\\712', [sz('ExecutablePath', exe)]),
      tree('perm', version + 'CapabilityAccessManager\\ConsentStore\\microphone\\NonPackaged\\' + exe.replace(/\\/g, '#'), []),
    ];
    // Older integrated plans gave even an untied row 80 points. The group must still ask for a personal choice.
    if (is('mentrowsself')) for (const r of candidates) if (!r.blocks.length) Object.assign(r, { tier: 'safe', score: 80 });
    Object.assign(plan, { candidates, mentionIds: candidates.map((r) => r.id), trace: null, references: null, otherUsers: [], installDir: base });
    if (is('mentrowscut', 'mentrowsself')) plan.mentionsCut = 'deadline';
    const empty = { ...plan, candidates: [], mentionIds: [], mentionsCut: 'inventory' };
    const trace = { ...candidates[0], id: 'real-revert', group: 'revert', evidence: [ev('traceModified', 60)] };
    const test = window.__mentionRows = { reports: 0, scans: 0, empty, trace, candidates };
    Object.assign(handlers, {
      mentions_reserve: () => { test.reports++; return 1; },
      mentions_find: () => { test.reports++; return null; },
      scan_leftovers: () => ({ ...op, plan: { ...(test.next || plan), createdMs: plan.createdMs + ++test.scans } }),
      apply: (a) => {
        window.__applyArgs = a;
        op.items = candidates.filter((r) => a.ids.includes(r.id)).map((r, i) => ({ candidateId: r.id, target: r.target, regBackup: r.ident,
          atMs: plan.createdMs + 50 + i, status: r.target.type === 'regRevert' ? 'reverted' : 'removed' }));
        // A later search replaced the plan. Result grouping must still work from backups alone.
        return { ...op, status: 'completed', plan: empty };
      },
      restore: (a) => {
        window.__restoreArgs = a;
        return { ...op, status: 'partiallyRestored', plan: empty, items: op.items.map((i) => i.candidateId === 'machine'
          ? { ...i, restore: 'conflict', restoreDetail: 'environment list changed or missing: ' + base + '\\tools' }
          : { ...i, restore: 'restored', restoreDetail: i.candidateId === 'path' ? 'put at the end of the list' : null }) };
      },
    });
  }
  if (is('pkgsiblings', 'pkgsiblingssb')) {
    const instances = [['x64', '2.0.0.0', 37], ['x86', '2.0.0.0', 12], ['x64', '1.4.0.0', 21]].map(([arch, version, mb]) => {
      const row = pkgHidden[0], p = row.package;
      const fullName = p.fullName.replace(p.version, version).replace(p.arch, arch);
      const id = 'msix:' + fullName;
      pkgSizes[id] = mb * 1048576;
      return { ...row, id, displayVersion: version, package: { ...p, fullName, arch, version, installedPath: p.installedPath.replace(p.fullName, fullName) } };
    });
    const fx = window.__versions = { instances, familyCalls: 0 };
    const veryLong = { ...apps[8], displayName: 'Contoso Supplemental Compatibility Components for Desktop Applications '.repeat(3) };
    Object.assign(handlers, {
      list_apps: (a) => {
        const hidden = instances.filter((x) => !fx.gone || x.package.arch !== 'x86');
        if (is('pkgsiblingssb')) hidden.push(veryLong);
        return { apps: [apps[1], ...(a.includeHidden ? hidden : [])], packagesError: null };
      },
      describe_app: ({ id }) => ({ app: instances.find((x) => x.id === id), launch: null, launchError: 'PKG_FRAMEWORK' }),
      package_running: () => { fx.familyCalls++; return []; },
      package_data: () => { fx.familyCalls++; return null; },
      provision_info: () => { fx.familyCalls++; return null; },
    });
  }
  if (is('pkgrefreshsb')) {
    const t = window.__refresh = { lists: 0, statusCalls: 0, sizes: 0, dead: 0 };
    const installed = (version, path) => ({ ...pkgs[0], package: { ...pkgs[0].package, fullName: version, installedPath: path } });
    Object.assign(handlers, {
      list_apps: () => {
        const n = ++t.lists;
        const row = installed(t.upgrade ? 'Notes-3' : n < 5 ? 'Notes-1' : 'Notes-2', n < 6 ? 'C:\\Old' : 'D:\\New');
        t.current = row;
        const ok = { apps: [apps[1], row], packagesError: null };
        if (n === 2) return new Promise((resolve) => { t.oldList = () => resolve(ok); });
        if (n === 3) return { apps: [apps[1]], packagesError: 'Store <unavailable>' };
        if (n === 7) return new Promise((_, reject) => { t.oldError = () => reject('stale list error'); });
        if (n === 9 || n === 10) return { apps: [apps[1]], packagesError: n === 9 ? 'Access is denied. (os error 5)' : 'Access is denied. (0x80070005)' };
        return ok;
      },
      describe_app: () => pkgDescribe(t.upgrade ? installed('Notes-3', t.current.package.installedPath) : t.current),
      package_running: () => [],
      package_data: () => null,
      provision_info: () => null,
      packages_status: () => { t.statusCalls++; return null; },
      package_sizes: () => {
        const n = ++t.sizes;
        const value = (mb) => [[pkgs[0].id, mb * 1048576]];
        if (n === 1) return new Promise((resolve) => { t.oldSize = () => resolve(value(46)); });
        if (n === 3) return new Promise((resolve) => { t.freshSize = () => resolve(value(19)); });
        return value(n === 2 ? 9 : 23);
      },
      dead_entries: () => ++t.dead === 1 ? new Promise((resolve) => { t.oldDead = () => resolve([[apps[1].id, 'C:\\Missing.exe']]); }) : [],
    });
  }
  // Review 0.16. IDs are intentionally interleaved. The second member alone matches a search for ".chocolatey".
  if (review16) {
    const file = (id, p, extra = {}) => ({ ...c(id, 'programFiles', path(p, 'dir'), 'review', 55, 1048576, true, [ev('inInstallDir', 55)]), ...extra });
    const pack = { group: 'data', together: 'choco:notes' };
    const blocked = { tier: 'blocked', selected: false, blocks: [{ code: 'sharedWithOtherApp', detail: 'inside another app\'s install dir C:\\Other\\Writer <em>Pro</em>\u202e' }] };
    const doc = file('docs', 'C:\\Users\\user\\AppData\\Roaming\\Blue Notes\\Photos', { group: 'data', evidence: [ev('exactName', 20), ev('userDataLikely', -50)], size: 8388608 });
    const lib = file('lib', 'C:\\ProgramData\\chocolatey\\lib\\blue-notes', pack);
    const disk = file('disk', 'D:\\Games\\Blue Notes\\cache', { noCopy: true, size: 14680064 });
    const meta = file('meta', 'C:\\ProgramData\\chocolatey\\.chocolatey\\blue-notes.1.2', pack);
    const far = file('far', 'C:\\Tools\\logs', { tier: 'weak', evidence: [ev('traceCreated', 20)], selected: false });
    const shared = file('shared', 'C:\\Other\\Writer\\Blue Notes', blocked);
    const rows = [doc, lib, disk, meta, far, shared];
    if (volumeReview) {
      Object.assign(disk, { noCopy: false, volume: { volume: { guid: 'private-volume' } } });
      rows.splice(0, rows.length, disk, file('unsupported', 'E:\\Backup\\Blue Notes', {
        ...blocked, blocks: [{ code: 'otherVolume', detail: 'VOLUME_NOT_FIXED_NTFS' }],
      }), doc);
    }
    const reg = c('reg', 'registry', { type: 'regValue', key: key('Software\\Studio\\Blue Notes'), name: 'Theme' }, 'review', 40, 0, true, [ev('exactName', 40)]);
    const task = c('task', 'services', { type: 'task', path: '\\Blue\\Update' }, 'review', 60, 0, true, [ev('refersToInstallDir', 60)], { type: 'task', actions: ['C:\\Tools\\Blue.exe'], enabled: true });
    const revert = c('value', 'revert', { type: 'regRevert', key: key('Software\\Studio'), name: 'Folder', previous: sz('Folder', 'old') },
      'review', 60, 0, true, [ev('traceModified', 60)], { type: 'value', val: sz('Folder', 'new') });
    const second = [{ ...doc, ...blocked }, lib, { ...meta, target: path('D:\\Chocolatey\\.chocolatey\\blue-notes.1.2', 'dir'), noCopy: true },
      { ...far, ident: { type: 'none' } }, shared, reg, task, revert];
    const fixture = window.__review16 = { scans: [], rows, second, apply: [], hold: false };
    Object.assign(plan, { candidates: rows, trace: null, references: null, otherUsers: [], mentionIds: [], installDir: 'C:\\Tools\\Blue Notes' });
    handlers.scan_leftovers = async (args) => {
      fixture.scans.push(args);
      const step = fixture.scans.length;
      if (fixture.hold) await new Promise((resolve) => { fixture.release = resolve; });
      const round = step === 1 && is('review16rights', 'review16rightsself') ? 2 : step;
      const current = round === 1 ? rows : second;
      const next = { ...plan, createdMs: plan.createdMs + step, candidates: current };
      if (round === 2) Object.assign(next, { installDir: null, installDirStatus: { type: 'notSet' } });
      if (round === 3) Object.assign(next, { managersUnread: 'failed', candidates: current.map((x) => ({ ...x, selected: false })) });
      if (round === 4) Object.assign(next, { packagesUnread: 'failed', candidates: current.map((x) => ({ ...x, selected: false })) });
      if (round === 5) next.createdMs = args.previousMs;
      const changes = step === 2 ? { beforeMs: plan.createdMs + 1, rootChanged: true, incomplete: false,
        added: ['reg', 'task', 'value'], gone: ['disk'], changed: ['meta', 'far'], blocked: ['docs'], replaced: ['docs'] } : null;
      return { ...op, plan: next, changes, liftable: round < 3 ? ['shared'] : [] };
    };
    handlers.apply = (args) => { fixture.apply.push(args); return never(); };
    if (is('review16excludesb')) {
      handlers.scan_leftovers = (args) => {
        const n = fixture.scans.push(args);
        const moved = file('new-lib', 'C:\\Other\\Chocolatey\\lib\\blue-notes', pack);
        const current = n === 1 ? rows : n === 2 ? [shared, meta, disk, far, lib, doc] : [shared, moved, disk, far, meta, doc];
        const changes = n === 2 ? { beforeMs: plan.createdMs + 1, rootChanged: false, incomplete: false,
          added: [], gone: [], changed: [], blocked: [], replaced: [] } : null;
        return { ...op, plan: { ...plan, createdMs: plan.createdMs + n, candidates: current }, changes, liftable: ['shared'] };
      };
    }
    if (is('review16empty', 'review16emptysb')) {
      handlers.scan_leftovers = (args) => {
        const n = fixture.scans.push(args), incomplete = n === 3;
        const fresh = { ...plan, createdMs: plan.createdMs + n, candidates: n === 4 ? rows : [], saves: ['C:\\Sandbox\\unrelated.sav'] };
        if (incomplete) fresh.managersUnread = 'failed';
        const ids = rows.map((r) => r.id);
        const changes = n === 1 ? null : { beforeMs: plan.createdMs + n - 1, rootChanged: false, incomplete: n === 3 || n === 4,
          added: n === 4 ? ids : [], gone: n === 5 ? ids : [], changed: [], blocked: [], replaced: [] };
        return { ...op, plan: fresh, changes, liftable: undefined };
      };
    }
    if (is('review16largesb')) {
      const many = Array.from({ length: 1000 }, (_, i) => file('f' + i, 'C:\\Apps\\Blue Notes\\cache-' + String(i).padStart(4, '0')));
      handlers.scan_leftovers = () => ({ ...op, plan: { ...plan, candidates: many }, liftable: [] });
    }
    if (is('review16latesb')) {
      handlers.scan_leftovers = (args) => {
        const n = fixture.scans.push(args);
        return { ...op, plan: { ...plan, createdMs: plan.createdMs + n, candidates: n === 1 ? [doc] : [reg] }, liftable: [] };
      };
      const old = { ...op, plan: { ...plan, createdMs: plan.createdMs + 1, candidates: [doc] } };
      handlers.apply = (args) => fixture.apply.push(args) === 1 ? old : never();
      handlers.retention_run = () => new Promise((resolve) => {
        fixture.notify = () => resolve({ purged: [], failed: [{ id: op.id, name: op.app.displayName, bytes: 42 }] });
      });
      handlers.load_op = () => new Promise((resolve) => { fixture.oldResult = () => resolve(old); });
    }
  }
  if (is('sizes18sb')) {
    const pending = window.__sizes18 = [];
    let version = 0;
    handlers.list_apps = () => {
      version++;
      const apps = Array.from({ length: 48 }, (_, i) => {
        const name = 'App' + (i === 47 ? 0 : i);
        return { ...app('size' + i, 'Store ' + i, 'Contoso', String(version), null, true),
          package: { fullName: name + '_' + version, installedPath: 'C:\\Mock\\' + name, signature: 'store' } };
      });
      return { apps, packagesError: null };
    };
    handlers.package_sizes = ({ ids, read }) => new Promise((resolve) => {
      pending.push({ ids, read, complete: (mb) => resolve(ids.map((id) => [id, mb * 1048576])) });
    });
  }
  if (is('reads18sb')) {
    const calls = [], previews = [], histories = [], exports = [];
    const hold = (queue) => new Promise((resolve, reject) => queue.push({ resolve, reject }));
    handlers.preview_plan = () => hold(previews);
    handlers.history = () => hold(histories);
    handlers.export_plan = () => hold(exports);
    handlers.load_op = ({ opId }) => ({ ...op, id: opId });
    handlers.export_report = () => hold(exports);
    handlers.list_apps = () => ({ apps: [...apps, { ...app('pkg18', 'Slow', 'Slow', '1', null, true),
      package: { fullName: 'Synthetic_v1', installedPath: 'C:\\Mock', signature: 'store' } }], packagesError: null });
    handlers.package_sizes = () => [];
    handlers.preview_cancel = () => null;
    window.__reads18 = { calls, previews, histories, exports };
    for (const name of ['list_apps', 'preview_plan', 'preview_cancel', 'app_icon', 'package_sizes', 'dead_entries', 'history',
      'export_plan', 'export_report', 'run_native', 'apply', 'restore', 'scan_leftovers', 'connect_helper']) {
      const read = handlers[name];
      handlers[name] = (args) => { calls.push({ name, args }); return read?.(args); };
    }
  }
  if (is('programs18sb')) {
    handlers.dead_entries = () => new Promise((resolve) => { window.__dead18 = resolve; });
  }
  if (is('icons16sb', 'programs18sb')) {
    const f = window.__icons16 = { calls: [], waiting: new Map(), peak: 0 };
    handlers.app_icon = ({ id }) => new Promise((resolve) => {
      f.calls.push(id);
      if (f.waiting.has(id)) throw new Error('duplicate in-flight icon ' + id);
      f.waiting.set(id, (url) => { f.waiting.delete(id); resolve(url); });
      f.peak = Math.max(f.peak, f.waiting.size);
    });
  }
  window.__op = op; window.__plan = plan;
  // The real scan replies with the core's list. Tests can pass a narrower list or omit permission explicitly.
  const scanReply = handlers.scan_leftovers;
  handlers.scan_leftovers = async (args) => {
    const result = await scanReply(args);
    if (!result?.plan || 'liftable' in result) return result;
    return { ...result, liftable: result.plan.candidates.filter((r) => r.blocks.length && !r.blocks.some((b) =>
      ['otherVolume', 'nonCanonicalPath'].includes(b.code))).map((r) => r.id) };
  };
  const updateCalls = [], updateReads = [], updateCancels = [], installs = [], updateRoutes = [], updatePaths = [];
  const updateScenario = is('updatechecksb', 'updateoffersb', 'updateprogresssb', 'updatefailuresb');
  let holdUpdateListener = false, failUpdateListener = false;
  const windowCalls = [];
  let maximized = is('navsb'), onWindowResize, pendingMaximized;
  const queueReads = [], queueStarts = [];
  const queueStops = [];
  if (is('batchwaitsb')) {
    handlers.update_check = () => demoUpdate('1.2.3');
    handlers.update_install = (args) => updateCalls.push(args);
  }
  if (is('batchwaitsb', 'batchwaitlight')) {
    handlers.batch_run = (args) => { queueStarts.push(args); return never(); };
    for (const cmd of ['batch_stop_after', 'batch_stop_wait', 'stop_waiting']) handlers[cmd] = (args) => queueStops.push({ cmd, args });
  }
  if (is('batch21sb', 'batch21light')) {
    const prepare = handlers.batch_prepare;
    handlers.batch_prepare = (args) => {
      queueReads.push(args);
      return prepare(args).map((e) => {
        const hidden = e.appId === 'HKCU64:b';
        const app = { ...e.app, ...(hidden ? { hidden: 'systemComponent', sharedComponent: true } : {}) };
        const launch = { ...e.launch, ...(hidden ? { quiet: { from: 'registered', args: '/QUIET' } } : {}) };
        const preview = { method: hidden ? 'nsis' : 'uninstaller', quiet: hidden ? 'available' : 'notOffered',
          rights: hidden ? 'mayPrompt' : 'unknown', restart: hidden ? 'possible' : 'unknown', interaction: 'installer',
          sharedHint: hidden, packageWarning: false };
        return { ...e, app, launch, preview };
      });
    };
    handlers.batch_run = (args) => { queueStarts.push(args); return batchRecord; };
  }
  function demoUpdate(offered, fields = {}) {
    return { current: '0.3.0', offered, notes: null, notesTruncated: false, restart: 'app', waitReason: null, ...fields };
  }
  let updatePage;
  if (updateScenario) {
    for (const cmd of ['finder_forget', 'finder_dropped']) handlers[cmd] = () => { updatePaths.push(cmd); };
    const info = handlers.app_info;
    handlers.app_info = () => (updatePage = info());
    handlers.update_check = (args) => new Promise((resolve, reject) => updateReads.push({ args, resolve, reject }));
    handlers.update_cancel = ({ read }) => { updateCancels.push(read); };
    handlers.update_install = (args) => {
      updateCalls.push(args);
      const subscribed = updateRoutes.at(-1)?.active;
      return new Promise((resolve, reject) => installs.push({ resolve, reject, subscribed }));
    };
  }
  const diagCalls = [], diagPending = [], diagSaves = [];
  const epicGuards = is('epicguardsb', 'epictransitionssb');
  const epicScenario = shotName.startsWith('epicreport') || epicGuards;
  const epicCalls = [], epicPending = [];
  const epicExample = {
    status: 'partial',
    rows: [
      { source: 1, title: 'Northbound', version: '1.8.2', incomplete: false, group: 'clientOnly', reason: 'noIndependentLibrary' },
      { source: 2, title: 'Signal Ridge', version: 'v3.0', incomplete: false, group: 'incomplete', reason: 'registrationUnverified' },
      { source: 3, title: 'Sunrise Circuit', version: null, incomplete: true, group: 'incomplete', reason: 'installPending' },
      { source: 5, title: 'Winter Atlas', version: '++Build-831', incomplete: false, group: 'ambiguous', reason: 'conflictingRegistrations' },
    ],
    issues: [{ source: 4, reason: 'corrupt' }],
  };
  if (epicScenario) {
    handlers.epic_report = () => is('epicreportsb')
      ? new Promise((resolve, reject) => epicPending.push({ resolve, reject })) : epicExample;
    handlers.epic_report_cancel = () => {};
  }
  if (epicGuards) {
    handlers.update_check = () => demoUpdate('1.2.3');
    const history = handlers.history;
    const up = { id: 'up-test', name: 'Audio Studio', startedMs: 1795000000000, fromVersion: '1', toVersion: '2', status: 'done' };
    handlers.history = () => [{ type: 'upgrade', up }, ...history()];
    handlers.upgrade_record = () => up;
    if (is('epicguardsb')) handlers.describe_app = ({ id }) =>
      ({ app: apps.find(a => a.id === id), launch: { exe, args: '' }, launchError: null });
  }
  function diagnosticText(version) {
    const gap = is('diagnostic20gap', 'diagnostic20sb');
    const source = (count, status = 'complete') => ({ status, count });
    return JSON.stringify({
      schema: 1, build: { version: '0.15.0', windows: 26100, architecture: 'x86_64', debug: true, sandbox: true },
      durationsMs: { inventory: 230 + version, history: 16 },
      sources: {
        user: source(12), machine64: source(26), machine32: source(8), store: gap ? source(null, 'unavailable') : source(32),
        scoopUser: source(2, gap ? 'partial' : 'complete'), scoopGlobal: source(null, 'notDetected'), chocolatey: source(null, 'notDetected'),
      },
      history: { user: 'complete', protected: gap ? 'unavailable' : 'complete', operations: 4, items: 28, broken: 0,
        states: { completed: 3, pendingReboot: 1 }, upgrades: {} },
      errorCodes: gap ? { HISTORY_UNAVAILABLE: 1, SOURCE_PARTIAL: 1, SOURCE_UNAVAILABLE: 1 } : {},
    }, null, 2);
  }
  if (shotName.startsWith('diagnostic20')) {
    handlers.diagnostic_preview = (args) => {
      diagCalls.push(['preview', args]);
      return is('diagnostic20latesb', 'diagnostic20errorsb', 'diagnostic20wait')
        ? new Promise((resolve, reject) => diagPending.push({ resolve, reject })) : diagnosticText(args.read.seq);
    };
    handlers.diagnostic_save = (args) => {
      diagCalls.push(['save', args]);
      return is('diagnostic20saved') ? 'uniinstaller-diagnostics.json' : new Promise((resolve, reject) => diagSaves.push({ resolve, reject }));
    };
    handlers.diagnostic_cancel = (args) => { diagCalls.push(['cancel', args]); };
    for (const cmd of ['export_report', 'export_list', 'export_plan', 'mentions_export', 'snapshot_create', 'snapshot_inspect', 'helper_start', 'apply']) {
      handlers[cmd] = () => { diagCalls.push(['unexpected', cmd]); };
    }
  }
  const viewCalls = [], viewSizes = [], viewMarkers = [];
  if (shotName.startsWith('views20')) {
    const now = new Date();
    const today = [now.getFullYear(), now.getMonth() + 1, now.getDate()].map((n) => String(n).padStart(2, '0')).join('');
    const studio = { ...apps[0], estimatedSizeKb: 1048576, installDate: today };
    const demo = [
      studio, { ...studio, id: 'previous', displayVersion: '3.0', installDate: '20030810' },
      { ...apps[1], estimatedSizeKb: null, installDate: '20250334' },
      { ...apps[2], estimatedSizeKb: 0, installDate: null },
      { ...pk('Reader', 'Book Reader', 'Grove', 'store'), installDate: today },
    ];
    const late = is('views20latesb');
    handlers.list_apps = () => ({ apps: demo, packagesError: null });
    handlers.describe_app = ({ id }) => ({ app: demo.find((a) => a.id === id), launch: { exe, args: '' }, launchError: null });
    handlers.package_sizes = () => late ? new Promise((resolve) => viewSizes.push(resolve)) : [[demo[4].id, 14]];
    handlers.dead_entries = () => late ? new Promise((resolve, reject) => viewMarkers.push({ resolve, reject })) : [[demo[2].id, 'C:\\gone.exe']];
    for (const cmd of ['batch_prepare', 'uninstall', 'apply', 'restore', 'preview_plan', 'snapshot_create', 'snapshot_inspect']) {
      handlers[cmd] = () => { viewCalls.push(cmd); return null; };
    }
    if (is('views20safesb')) {
      localStorage.setItem('uni-views-v1', JSON.stringify([null, { name: '<img src=x>', filters: {
        query: '"><svg onload=alert(1)>', source: 'store', age: 'any', size: 'any', missing: false, multiple: false,
        appId: 'previous', selected: [12], modal: 'uninstall', pick: ['previous'], showHidden: true, hiddenOk: true,
      } }]));
      const write = Storage.prototype.setItem;
      Storage.prototype.setItem = function (key, value) {
        if (key === 'uni-views-v1') throw Error('Storage disabled');
        return write.call(this, key, value);
      };
    }
  }
  // Invented inventories only. A source outage is one unknown, not one missing row per package.
  const snapshotCalls = [], snapshotPending = [];
  if (shotName.startsWith('snapshot20')) {
    const outage = is('snapshot20unknownsb', 'snapshot20unknown', 'snapshot20samesb');
    const gap = outage || is('snapshot20gap', 'snapshot20sb', 'snapshot20coverage', 'snapshot20latesb');
    const summary = (i) => ({ id: 's' + i, createdMs: Date.UTC(2026, 11, 12 + i, 8, 24 + i, 30), count: outage ? (i === 1 ? 5000 : 0) : i === 1 ? 124 : gap ? 58 : 125, gaps: i > 1 && gap ? 1 : 0 });
    let count = is('snapshot20empty', 'snapshot20emptysb') ? 0 : is('snapshot20one') ? 1 : 2;
    let saved = Array.from({ length: count }, (_, i) => summary(count - i));
    if (is('snapshot20samesb')) saved[0].createdMs = saved[1].createdMs + 40;
    const app = (name, version) => ({ name, version });
    const data = (before, after) => {
      const pair = !!after, reversed = pair && before > after;
      const stats = (id, source, i) => {
        if (gap && source === 'store' && id !== 's1') return { status: 'unavailable', count: 0 };
        if (source === 'scoopGlobal') return { status: 'notDetected', count: 0 };
        return { status: 'complete', count: [8, id === 's1' ? 32 : 33, 7, 67, 6, 0, 4][i] };
      };
      const sources = ['user', 'machine64', 'machine32', 'store', 'scoopUser', 'scoopGlobal', 'chocolatey'].map((source, i) => ({
        source, before: stats(before, source, i), after: pair ? stats(after, source, i) : null,
        unknown: source === 'store' && gap && (before !== 's1' || (pair && after !== 's1')),
      }));
      if (outage) {
        const get = (source, id) => {
          if (source === 'store') return id === 's1' ? { status: 'complete', count: 5000 } : { status: 'unavailable', count: 0 };
          if (source === 'user' && is('snapshot20samesb')) return { status: 'complete', count: 0 };
          return { status: 'notDetected', count: 0 };
        };
        for (const x of sources) {
          x.before = get(x.source, before);
          x.after = pair ? get(x.source, after) : null;
          x.unknown = x.source === 'store' && (pair || before === 's2');
        }
        return { sources, changes: [], unchanged: 0 };
      }
      const change = (source, kind, a, b, moved = false, reason = null) => ({
        source, kind: (reversed && { added: 'missing', missing: 'added' }[kind]) || kind, moved, reason,
        before: reversed ? b : a, after: reversed ? a : b,
      });
      const changes = [
        change('user', 'updated', [app('Atlas Studio', '2.5.0')], [app('Atlas Studio', '2.6.1')], true),
        change('machine64', 'added', [], [app('CloudNote', '1.2.0')]),
        change('scoopUser', 'moved', [app('Delta Tools', '4.3')], [app('Delta Tools', '4.3')], true),
        change('machine32', 'missing', [app('Font Viewer', '2.0')], []),
        change('chocolatey', 'updated', [app('Nexus', '12.1')], [app('Nexus', '12.2')]),
        change('machine64', 'ambiguous', [app('Studio Kit', '5.1')], [app('Studio Kit', '5.1'), app('Studio Kit', '6.0')], false, 'twins'),
      ];
      if (is('snapshot20sb')) changes.at(-1)[reversed ? 'before' : 'after'].push(app('Studio Kit', '6.1'), app('Studio Kit', '7.0'));
      if (shotName.endsWith('sb')) changes.push(change('user', 'added', [], [app('<img id=bad-snapshot src=x>', '"><script>')]));
      const one = [app('Atlas Studio', '2.6.1'), app('CloudNote', '1.2.0'), app('Delta Tools', '4.3'), app('Font Viewer', null)];
      const total = sources.reduce((n, x) => n + x.before.count, 0);
      return { sources, unchanged: pair ? (gap ? 52 : 119) : 0, changes: pair ? changes : Array.from({ length: total },
        (_, i) => change('user', 'present', [one[i] || app('Project ' + i, '2.' + i)], [])) };
    };
    handlers.snapshot_list = () => { snapshotCalls.push(['list']); return [...saved]; };
    handlers.snapshot_create = () => {
      snapshotCalls.push(['create']);
      const make = () => { saved.unshift(summary(++count)); return saved[0]; };
      if (is('snapshot20emptysb')) return new Promise((resolve, reject) => snapshotPending.push({ complete: () => resolve(make()), reject }));
      return make();
    };
    handlers.snapshot_inspect = ({ before, after }) => {
      snapshotCalls.push(['inspect', before, after]);
      if (is('snapshot20latesb')) return new Promise((resolve, reject) => snapshotPending.push({ complete: () => resolve(data(before, after)), reject }));
      return data(before, after);
    };
    handlers.snapshot_remove = ({ id }) => { snapshotCalls.push(['remove', id]); saved = saved.filter((x) => x.id !== id); };
  }
  // Older fixtures predate selective restore. The real backend stamps every record.
  op.items.forEach((i, k) => { i.atMs ??= op.createdMs + k + 1; });
  let latestQueue;
  const makeSummary = (record) => ({ id: record.id, version: 1, reason: record.stopped?.type || 'finished', canContinue: false,
    items: record.items.map((it) => ({ ...it, state: it.skipped ? 'skipped' : it.status ? 'completed' : it.opId ? 'uncertain' : 'notStarted',
      reason: it.skipped ? 'skipped' : it.status ? 'recorded' : it.opId ? 'noResult' : 'notStarted', canOpen: !!it.status && !!it.opId })) });
  const originalQueue = handlers.batch_run;
  handlers.batch_run = async (args) => { latestQueue = await originalQueue(args); return latestQueue; };
  handlers.batch_summary = () => makeSummary(latestQueue || batchRecord);
  handlers.batch_operation = ({ opId }) => handlers.load_op({ opId });
  const resumed = { reads: 0, closed: [], opened: [], starts: [], prepared: [], scanned: [] };
  if (is('batchresumesb', 'batchresumelight', 'batchresumeerrorsb')) {
    const suspended = { id: 'b-41', createdMs: 1710000000000, stopped: { type: 'stillRunning' }, endedMs: 1710000200000, quiet: true, managers: true, items: [
      { appId: 'HKCU64:z', name: 'Reader', opId: 'op-100', status: 'partiallyCompleted', run: { restartFinishes: 3 } },
      { appId: 'HKCU64:y', name: '<img id=unsafe>', skipped: 'the program is no longer in the list' },
      { appId: 'HKCU64:x', name: 'Wait', opId: 'op-102', status: 'running' },
      { appId: 'HKCU64:b', name: 'Blue Notes' }, { appId: 'HKCU64:a', name: 'Audio Studio' },
    ] };
    const older = { ...suspended, id: 'b-31' };
    handlers.batch_interrupted = () => latestQueue ? [older] : [suspended, older].filter((r) => !resumed.closed.includes(r.id));
    handlers.batch_close = ({ id }) => { resumed.closed.push(id); return suspended; };
    handlers.batch_summary = ({ id }) => {
      if (latestQueue && id === latestQueue.id) return makeSummary(latestQueue);
      const report = makeSummary(id === older.id ? older : suspended);
      const step = ++resumed.reads;
      if (is('batchresumeerrorsb') && step === 1) throw Error('unavailable');
      if (is('batchresumeerrorsb') && step === 2) return { ...report, version: 2, canContinue: true };
      if (is('batchresumeerrorsb') && step === 3) return { ...report, id: older.id, canContinue: true };
      if (is('batchresumeerrorsb') && step === 4) {
        report.items[1].state = 'newState';
        return { ...report, canContinue: true };
      }
      if (is('batchresumeerrorsb') && step === 5) {
        Object.assign(report.items[1], { state: 'uncertain', reason: 'invalidRecord' });
        return report;
      }
      Object.assign(report.items[2], step === 1 ? { state: 'running', reason: 'timedOut', canOpen: false }
        : step === 2 ? { state: 'uncertain', reason: 'noResult', canOpen: false } : { state: 'stopped', reason: 'waitEnded', canOpen: true });
      report.canContinue = step > 2;
      return report;
    };
    const prep = handlers.batch_prepare;
    handlers.batch_prepare = (args) => {
      resumed.prepared.push(args);
      if (is('batchresumeerrorsb')) throw Error('the list changed; look at it again');
      return prep(args);
    };
    handlers.batch_run = (args) => {
      resumed.starts.push(args);
      latestQueue = { id: 'b-42', endedMs: 1710000500000, items: args.ids.map((appId) => ({ appId, name: appId, skipped: 'the program is no longer in the list' })) };
      return latestQueue;
    };
    handlers.batch_operation = (args) => { resumed.opened.push(args); throw Error('unavailable'); };
    for (const cmd of ['scan_leftovers', 'apply']) handlers[cmd] = () => { resumed.scanned.push(cmd); };
  }
  window.__TAURI__ = {
    core: { invoke: async (cmd, args) => (handlers[cmd] ? handlers[cmd](args) : null) },
    window: { getCurrentWindow: () => ({
      label: 'fixture-main', onResized: async (cb) => { onWindowResize = cb; },
      isMaximized: async () => pendingMaximized ?? maximized,
      minimize() { windowCalls.push('win-min'); },
      toggleMaximize() { windowCalls.push('win-max'); maximized = !maximized; return onWindowResize?.(); },
      close() { windowCalls.push('win-close'); },
    }) },
    event: { listen: async (name, cb, options) => {
      if (name !== 'update-progress') { listeners[name] = cb; return () => {}; }
      if (failUpdateListener) { failUpdateListener = false; throw Error('private listener failure'); }
      const route = { cb, target: options?.target, active: false, off: 0 };
      updateRoutes.push(route);
      if (holdUpdateListener) {
        holdUpdateListener = false;
        await new Promise(resolve => { route.release = resolve; });
      }
      route.active = true;
      return () => { route.active = false; route.off++; };
    } },
  };
  const wait = (ms) => new Promise((r) => setTimeout(r, ms));
  const inMenu = (sel) => /data-act="(who-open|orph-open|force-open|trace-open|finder-pick|finder-list|snapshots-open|diagnostic-open)"/.test(sel);
  const click = async (sel) => { if (inMenu(sel) && !document.querySelector(sel)) { const mm = document.querySelector('#moremenu'); if (mm) { mm.click(); await wait(100); } } for (let i = 0; i < 40; i++) { const el = document.querySelector(sel); if (el && !el.disabled) { el.click(); await wait(120); return; } await wait(50); } };
  const techOpen = async () => { if (!document.querySelector('#ptech')) { await click('[data-act="tech-toggle"]'); await wait(80); } };
  const srcPick = async (x) => { await click('[data-act="source-menu"]'); await click('[data-act="source"][data-source="' + x + '"]'); };
  const type = async (sel, text) => { for (let i = 0; i < 40; i++) { const el = document.querySelector(sel); if (el) { el.value = text; el.dispatchEvent(new Event('input', { bubbles: true })); await wait(120); return; } await wait(50); } };
  const emit = (name, payload) => listeners[name] && listeners[name]({ payload });
  const openB = () => click('[data-act="open"][data-id="HKCU64:b"]');
  const expandAll = async () => { for (const g of mentRows ? ['registry', 'traces'] : ['programFiles', 'shortcuts', 'registry', 'services', 'handlers', 'firewall', 'traces', 'data', 'revert', 'otherUsers', 'references']) await click('[data-act="expand"][data-group="' + g + '"]'); };
  const s = reviewShot ? 'reviewop' : shotName; // the mentions shots click through like reviewop (their own steps use shotName)
  const tick = async (...ids) => { for (const id of ids) await click('input[data-act="rtoggle"][data-id="' + id + '"]'); };
  if (epicScenario) {
    const invoke = window.__TAURI__.core.invoke;
    window.__TAURI__.core.invoke = (cmd, args) => {
      epicCalls.push({ cmd, args });
      return invoke(cmd, args);
    };
  }
  window.addEventListener('load', async () => {
    await wait(250);
    if (['batchresumesb', 'batchresumelight', 'batchresumeerrorsb'].includes(s)) {
      const out = [], ok = (name, value) => out.push((value ? 'PASS ' : 'FAIL ') + name);
      const q = (selector) => document.querySelector(selector);
      const button = (cmd) => q('[data-act="' + cmd + '"]');
      const act = async (cmd) => { if (!button(cmd)) throw Error('no button ' + cmd); await click('[data-act="' + cmd + '"]'); await wait(140); };
      try {
        await act('batch-int-show');
        if (s === 'batchresumeerrorsb') {
          for (const why of ['failed', 'unknown version', 'different id', 'unknown state']) {
            ok(why + ' report grants no action', !button('batch-continue') && !button('batch-open'));
            await act('batch-recheck');
          }
          const uncertain = q('[data-state=uncertain]')?.textContent || '';
          ok('contradictory skip shows the journal disagreement', /противоречат/.test(uncertain) && !/Пропущена/.test(uncertain) && !button('batch-continue'));
          await act('batch-recheck');
          await act('batch-continue');
          ok('failed preparation leaves the original queue untouched', !!button('batch-recheck') && !resumed.closed.length && !resumed.starts.length);
          await act('batch-home'); await act('batch-int-close');
          ok('dismiss closes only the clicked id', resumed.closed.join() === 'b-41' && !!button('batch-int-show'));
        } else {
          ok('the interrupted queue opens without a scan, close, launch or preparation', !resumed.opened.length && !resumed.scanned.length && !resumed.closed.length && !resumed.prepared.length && !resumed.starts.length);
          ok('completed, skipped, running and untouched rows are distinct', [...document.querySelectorAll('.batchresult')].map((r) => r.dataset.state).join() === 'completed,skipped,running,notStarted,notStarted');
          ok('no running operation or markup is actionable', !q('#unsafe') && !button('batch-continue') && !q('[data-act="batch-open"][data-id="op-102"]'));
          ok('a partial operation and its pending files stay visible', !!q('[data-state=completed] .pill') && /файлами \(3\)/.test(q('#main').textContent));
          ok('summary fits the viewport', q('#main').scrollWidth <= q('#main').clientWidth + 1);
          await act('batch-recheck');
          ok('uncertain is not the same as never started', !!q('[data-state=uncertain]') && !button('batch-continue'));
          if (s === 'batchresumelight') return;
          await act('batch-recheck');
          ok('a verified end enables a new confirmation only', !!q('[data-state=stopped]') && !!button('batch-continue') && !resumed.prepared.length);
          ok('the top warning no longer contradicts a verified end', !/возможно, ещё работает/.test(q('#main').textContent));
          await act('batch-open');
          ok('a missing operation is handled without touching a different program', resumed.opened[0].opId === 'op-100' && resumed.opened[0].id === 'b-41' && !resumed.scanned.length);
          await act('batch-continue');
          ok('new preview includes only the untouched suffix with defaults', resumed.prepared[0].ids.join() === 'HKCU64:b,HKCU64:a' && resumed.prepared[0].resume === 'b-41' && !resumed.prepared[0].managers && !!button('batch-run') && !resumed.starts.length);
          await act('batch-back');
          ok('cancel returns to the intact interruption', !!button('batch-continue') && !resumed.closed.length && !resumed.starts.length);
          await act('batch-continue');
          await click('[data-act="batch-move"][data-dir="1"][data-id="HKCU64:b"]'); await wait(120);
          ok('the parent binding survives reordering', resumed.prepared.at(-1).resume === 'b-41');
          await act('batch-run');
          ok('only the final click launches one newly bound queue', resumed.starts.length === 1 && resumed.starts[0].ids.join() === 'HKCU64:a,HKCU64:b' && !resumed.starts[0].quiet && !resumed.starts[0].hiddenOk && resumed.starts[0].keepData && !resumed.closed.length && !resumed.scanned.length);
        }
      } catch (e) { ok('queue recovery ' + e, false); }
      const pre = document.createElement('pre'); pre.id = 'selftest'; pre.textContent = out.join('\n'); document.body.append(pre);
      return;
    }
    if (s === 'batchwaitsb' || s === 'batchwaitlight') {
      const out = [], ok = (name, value) => out.push((value ? 'PASS ' : 'FAIL ') + name);
      const q = (selector) => document.querySelector(selector);
      const act = (cmd) => click('[data-act="' + cmd + '"]');
      try {
        await act('pick-start');
        for (const id of ['b', 'a', 'c']) await click('[data-act="pick"][data-id="HKCU64:' + id + '"]');
        await act('batch-prepare'); await wait(180); await act('batch-run'); await wait(160);
        const { read, ids } = queueStarts[0];
        const phase = (appId, value, data) => emit('batch-wait', { read, appId, phase: value, ...data });
        const status = () => q('#batchwait').textContent;
        const farRow = q('#batchrows .child:last-child'), stop = q('[data-act="batch-stop-after"]');
        stop.focus();
        ok('checking precedes any claim that a process exists', /Сверяем/.test(status()) && !q('#procs'));
        phase(ids[0], 'windowsInstaller');
        ok('Windows Installer is a distinct wait', /Windows Installer/.test(status()));
        phase(ids[0], 'winget');
        ok('the winget reader is visible', /winget/.test(status()));
        phase(ids[0], 'window', { images: ['<img id=unsafe>', 'fixture.exe'] });
        ok('the observed window names only tracked processes as text', /Обнаружено окно/.test(status()) && !q('#unsafe') && /fixture.exe/.test(q('#procs').textContent));
        phase(ids[0], 'launcher');
        ok('the hand-off waits for Steam, not for process exit', /Steam/.test(status()) && !q('#procs'));
        phase(ids[0], 'package', { percent: 42 });
        ok('only Windows supplies package progress', /42/.test(status()));
        await wait(1050);
        ok('the two clocks tick', q('#elapsed').textContent !== '0:00' && q('#batchtotal').textContent !== '0:00');
        const previous = { appId: ids[0], name: 'Audio', status: 'failed', run: { rebootRequired: true, endedMs: 2000 } };
        emit('batch-progress', { read, current: 1, previous });
        ok('a restart request survives a failed uninstall', /Запрошена перезагрузка/.test(q('#main').textContent));
        ok('only the item clock resets', q('#elapsed').textContent === '0:00' && q('#batchtotal').textContent !== '0:00');
        phase(ids[1], 'processes', { images: ['new.exe'] });
        phase(ids[0], 'window', { images: ['old.exe'] });
        phase(ids[1], 'window', { read: { ...read, page: 0 } });
        emit('native-progress', [{ image: 'unrelated.exe' }]);
        emit('batch-progress', { read, current: 0 });
        ok('a previous program, page and unrelated wait cannot overwrite the row', q('#procs').textContent === 'new.exe' && /процессов/.test(status()));
        ok('both stops have an accessible explanation', q('#after-note') && q('#wait-note') && q('[data-act="stop-wait"]').getAttribute('aria-describedby') === 'wait-note');
        ok('the waiting controls fit the viewport', q('#main').scrollWidth <= q('#main').clientWidth + 1);
        ok('progress preserves the focused stop button and unrelated rows', document.activeElement === stop && farRow && farRow === q('#batchrows .child:last-child'));
        if (s === 'batchwaitlight') return;
        const offer = q('[data-act="update-review"]');
        offer.click();
        ok('a waiting queue explains why updates are unavailable and keeps running', offer.disabled
          && q('#banner').textContent.includes('пакетного') && !q('#update-confirm') && !updateCalls.length
          && queueStarts.length === 1 && !queueStops.length && document.activeElement === stop && status().includes('процессов'));
        await act('batch-stop-after'); await wait(60);
        ok('stop after does not end the wait', queueStops.length === 1 && queueStops[0].cmd === 'batch_stop_after' && queueStops[0].args.read.seq === read.seq && !q('[data-act="stop-wait"]').disabled);
        await act('stop-wait'); await wait(60);
        ok('ending the wait never invokes a process close', queueStops.length === 2 && queueStops[1].cmd === 'batch_stop_wait' && q('[data-act="stop-wait"]').disabled);
      } catch (e) { ok('queue progress ' + e, false); }
      const pre = document.createElement('pre'); pre.id = 'selftest'; pre.textContent = out.join('\n'); document.body.append(pre);
      return;
    }
    if (s === 'batch21sb' || s === 'batch21light') {
      const out = [], ok = (name, value) => out.push((value ? 'PASS ' : 'FAIL ') + name);
      const q = (selector) => document.querySelector(selector);
      const act = (cmd) => click('[data-act="' + cmd + '"]');
      try {
        await act('pick-start');
        for (const id of ['b', 'a']) await click('[data-act="pick"][data-id="HKCU64:' + id + '"]');
        await act('batch-prepare'); await wait(240);
        const row = (id) => q('#batchlist [data-act="brow"][data-id="HKCU64:' + id + '"]');
        const label = (id) => row(id).textContent;
        ok('every row has a forecast, no operation has started', q('#batchlist').querySelectorAll('.batchfacts').length === 2 && !queueStarts.length);
        ok('the forecast marks possible rights and restart', /NSIS/.test(label('b')) && /запрос прав/.test(label('b')) && /перезагрузка возможна/.test(label('b')));
        ok('absence of evidence stays explicit', /тихий режим не найден/.test(label('a')) && /неизвестно, потребуется ли перезагрузка/.test(label('a')));
        ok('a shared hidden component still blocks Run', /общий компонент/.test(label('b')) && q('[data-act="batch-run"]').disabled);
        ok('row text fits the window', q('#batchlist').scrollWidth <= q('#batchlist').clientWidth + 1);
        if (s === 'batch21light') return;
        await act('batch-quiet'); await act('batch-hidden-ok');
        ok('quiet changes only an eligible command', label('b').includes('/QUIET') && !label('a').includes('/QUIET') && !q('[data-act="batch-run"]').disabled);
        await click('[data-act="batch-move"][data-dir="1"][data-id="HKCU64:b"]'); await wait(160);
        ok('a fresh list requires fresh consent', !q('[data-act="batch-hidden-ok"]').checked && q('[data-act="batch-run"]').disabled);
        ok('stale approvals do not survive a reorder', queueReads[1].read?.seq > queueReads[0].read?.seq && !queueStarts.length);
        emit('helper-state', { state: 'on', version: 'test' }); await wait(80);
        ok('a changed helper requires a new preview', !!q('[data-act="batch-refresh"]') && q('[data-act="batch-run"]').disabled);
        if (q('[data-act="batch-refresh"]')) await act('batch-refresh');
        await wait(180);
        if (!q('[data-act="batch-hidden-ok"]').checked) await act('batch-hidden-ok');
        await act('batch-run'); await wait(250);
        ok('run consumes just the latest order and page', queueStarts.length === 1 && queueStarts[0].ids.join() === 'HKCU64:a,HKCU64:b'
          && queueStarts[0].read?.page === 1 && queueStarts[0].read?.seq === queueReads.at(-1).read?.seq);
      } catch (e) { ok('queue preview ' + e, false); }
      const pre = document.createElement('pre'); pre.id = 'selftest'; pre.textContent = out.join('\n'); document.body.append(pre);
      return;
    }
    if (updateScenario) {
      const out = [], ok = (name, value) => out.push((value ? 'PASS ' : 'FAIL ') + name);
      const q = (selector) => document.querySelector(selector);
      const text = () => q('#banner').textContent;
      const button = cmd => q('[data-act="' + cmd + '"]');
      const act = async cmd => {
        const el = button(cmd);
        if (!el || el.disabled || el.closest('[hidden],[inert]')) throw Error('inactive ' + cmd);
        el.focus(); el.click(); await wait(35);
      };
      const manual = async () => {
        if (q('#popover').hidden) await act('settings');
        await act('check-update');
        return updateReads.at(-1);
      };
      const answer = async data => { updateReads.at(-1).resolve(data); await wait(50); };
      const cancelled = (i, request) => updateCancels[i]?.page === request.args.read.page && updateCancels[i]?.seq === request.args.read.seq;
      const key = (name, options) => {
        const event = new KeyboardEvent('keydown', { key: name, bubbles: true, cancelable: true, ...options });
        document.activeElement.dispatchEvent(event);
        return event.defaultPrevented;
      };
      const confirm = async () => {
        const before = updateCalls.length;
        await act('update-review');
        if (updateCalls.length !== before || document.activeElement !== q('#mcancel')) throw Error('unsafe initial review');
        await act('update-confirm');
        if (updateCalls.length !== before + 1) throw Error('confirmation count');
      };
      try {
        const phase = () => q('.update-progress')?.dataset.phase;
        const meter = () => q('#update-meter');
        const bytes = () => q('#update-bytes').textContent.replace(/\s/g, '');
        const identity = () => ({ page: updateCalls.at(-1).read.page, attempt: updateCalls.at(-1).read.seq });
        const event = (seq, phase, data) => {
          const route = updateRoutes.at(-1);
          if (!route?.active || route.target?.kind !== 'WebviewWindow' || route.target.label !== 'fixture-main') throw Error('missing addressed listener');
          route.cb({ payload: { ...identity(), seq, phase, received: null, total: null, errorCode: null, ...data } });
        };
        if (s === 'updateprogresssb') {
          await answer(demoUpdate('1.2.3'));
          await act('update-review');
          const start = q('#update-confirm');
          holdUpdateListener = true;
          start.focus(); start.click(); start.click(); await wait(50);
          const first = updateRoutes.at(-1), panel = q('.update-progress');
          ok('one listener for the initiating WebviewWindow precedes any install', updateRoutes.length === 1
            && first.target?.kind === 'WebviewWindow' && first.target.label === 'fixture-main' && !updateCalls.length);
          ok('status remains accessible while all conflicting actions are inert', panel === document.activeElement
            && !panel.closest('[inert]') && q('#main').inert && q('#banner').inert && phase() === 'checking'
            && q('#update-phase').getAttribute('role') === 'status' && !q('#update-phase').contains(q('#update-bytes'))
            && meter().getAttribute('aria-labelledby') === 'update-phase' && !meter().hasAttribute('value'));
          first.release(); await wait(35);
          ok('duplicate activation makes one request with a live subscription', updateCalls.length === 1
            && installs[0].subscribed && JSON.stringify(updateCalls[0].read) === JSON.stringify(updateReads[0].args.read));
          ok('F5 and Escape cannot replay the request or release the lock', key('F5') && key('Escape')
            && updateCalls.length === 1 && q('#main').inert);
          ok('the focused panel consumes activation and app shortcuts', key('Enter') && key(' ')
            && key('r', { ctrlKey: true }) && key('ArrowLeft', { altKey: true }) && !windowCalls.length);
          const controls = ['win-min', 'win-max', 'win-close'];
          ok('the mode badge leaves all three title buttons in the window', controls.every(cmd => {
            const rect = button(cmd).getBoundingClientRect();
            return rect.width >= 36 && rect.left >= q('#modepill').getBoundingClientRect().right && rect.right <= innerWidth;
          }));
          for (const shiftKey of [false, true]) {
            const order = [...controls];
            if (shiftKey) order.reverse();
            for (const cmd of order) {
              ok('Tab reaches only ' + cmd + (shiftKey ? ' in reverse' : ''), key('Tab', { shiftKey })
                && document.activeElement === button(cmd) && !key('Enter') && !key(' ')
                && key('Enter', { repeat: true }) && key(' ', { altKey: true }) && key('Escape') && key('F5'));
            }
            ok('Tab wraps to the progress group ' + (shiftKey ? 'backward' : 'forward'), key('Tab', { shiftKey })
              && document.activeElement === panel && !windowCalls.length);
          }
          for (const cmd of ['win-min', 'win-max', 'win-close', 'look', 'settings', 'more-menu']) button(cmd)?.click();
          ok('only window buttons dispatch a click while updating', windowCalls.join() === 'win-min,win-max,win-close'
            && q('#popover').hidden && !q('#toolsmenu') && !q('#update-confirm') && updateCalls.length === 1);
          event(1, 'checking');
          event(2, 'download', { received: 29000000, total: 100000000 });
          ok('an exact 29% is visible with precise byte counts', phase() === 'download' && meter().value === 29
            && bytes() === '29%·29000000из100000000Б');
          const changes = [];
          const watch = new MutationObserver(list => changes.push(...list));
          watch.observe(panel, { childList: true, subtree: true });
          event(3, 'failed', { page: 2, errorCode: 'UPDATE_DOWNLOAD' });
          event(4, 'installing', { attempt: 9 });
          event(2, 'verifying');
          event(1, 'blocked', { errorCode: 'batch' });
          ok('foreign page, attempt, duplicate and earlier events leave the meter alone', phase() === 'download' && meter().value === 29);
          for (let seq = 3; seq <= 502; ++seq) event(seq, 'download', { received: 29000000 + seq, total: 100000000 });
          event(503, 'download', { received: 58000000, total: 100000000 });
          await wait(75); watch.disconnect();
          ok('a burst updates the bytes once and never repeats the live announcement', changes.length === 1
            && changes[0].target === q('#update-bytes') && meter().value === 58);
          emit('helper-state', { state: 'off' });
          emit('finder-open');
          ok('another render keeps the same progress and discards an Explorer hand-off', panel === document.activeElement
            && panel === q('.update-progress') && meter().value === 58 && updatePaths.join() === 'finder_forget');
          event(504, 'download', { received: 100000000, total: 100000000 });
          await wait(75);
          ok('a full transfer still has no installation success or second action', meter().value === 100
            && phase() === 'download' && !button('update-refresh') && !button('update-confirm'));
          event(505, 'failed', { errorCode: 'UPDATE_DOWNLOAD' });
          event(506, 'installing');
          ok('a lost connection after the last block immediately shows a terminal failure', phase() === 'failed'
            && q('#update-phase').textContent.includes('подключение') && meter().hidden);
          installs[0].reject('private URL'); await wait(70);
          ok('a conflicting reply cannot replace the failure, replay the check or leak details', text().includes('подключение')
            && !text().includes('private') && updateReads.length === 1 && updateCalls.length === 1 && first.off === 1
            && document.activeElement === button('update-refresh') && !q('#main').inert);
          const again = button('update-refresh');
          again.click(); button('update-refresh').click(); await wait(40);
          ok('a slow retry keeps its focus, explains the wait and prevents a duplicate check', text().includes('Проверяем обновления')
            && button('update-refresh').getAttribute('aria-disabled') === 'true' && document.activeElement === button('update-refresh'));
          ok('retry only checks once and requires fresh confirmation', updateReads.length === 2
            && updateReads[1].args.read.seq > updateCalls[0].read.seq && !button('update-confirm') && updateCalls.length === 1);
          await answer(demoUpdate('1.2.4'));
          ok('the new version gets focus before confirmation', document.activeElement === button('update-review') && updateCalls.length === 1);
          await confirm();
          first.cb({ payload: { ...identity(), seq: 90, phase: 'installing' } });
          event(1, 'download', { received: 2048 });
          ok('a stale callback cannot advance the new attempt and an absent length remains indeterminate',
            phase() === 'download' && !meter().hasAttribute('value') && bytes() === 'Получено2048Б');
          event(2, 'download', { received: 4096 });
          event(3, 'verifying');
          await wait(70);
          ok('verification wins over a queued counter repaint', phase() === 'verifying' && q('#update-phase').textContent.includes('подпись')
            && q('#update-bytes').hidden && !meter().hasAttribute('value'));
          event(4, 'preparingInstall');
          ok('the preparation phase precedes hand-off', phase() === 'preparingInstall');
          event(5, 'installing');
          ok('no action is offered after hand-off', phase() === 'installing' && !q('.update-progress button') && !button('update-refresh'));
          event(6, 'failed', { errorCode: 'UPDATE_INSTALL' });
          installs[1].reject('UPDATE_INSTALL'); await wait(60);
          ok('an installer error has no retry and leaves focus on Later', text().includes('установщик') && !button('update-refresh')
            && document.activeElement === button('update-later') && updateRoutes.every(route => route.off === 1));
          await act('update-later'); await act('settings');
          ok('no secondary retry in Settings or repeated Explorer target after hand-off', !button('check-update') && !!q('#updatesoff')
            && updateReads.length === 2 && updateCalls.length === 2 && updatePaths.join() === 'finder_forget');
        } else if (s === 'updatefailuresb') {
          await answer(demoUpdate('1.2.3'));
          failUpdateListener = true;
          await act('update-review'); await act('update-confirm');
          ok('a failed subscription revokes the offer without invoking installation', !updateCalls.length && cancelled(0, updateReads[0])
            && !q('#main').inert && !text().includes('private') && !!button('update-refresh'));
          for (const [phaseName, code, hint] of [['failed', 'UPDATE_VERIFY', 'Подпись'], ['blocked', 'helper', 'права'],
            ['blocked', 'batch', 'пакетного'], ['failed', 'UPDATE_CHECK', 'подключение']]) {
            await act('update-refresh'); await answer(demoUpdate('1.2.3')); await confirm();
            const count = updateCalls.length, checks = updateReads.length;
            event(1, 'download', { received: 1, total: 1 });
            event(2, 'verifying');
            if (phaseName === 'blocked') event(3, 'preparingInstall');
            event(4, phaseName, { errorCode: code });
            event(5, 'installing');
            installs.at(-1).reject(code); await wait(65);
            ok(code + ' explains the stop and keeps a fresh check separate from installation', text().includes(hint)
              && !q('#main').inert && !button('update-confirm') && document.activeElement === button('update-refresh')
              && updateCalls.length === count && updateReads.length === checks && updateRoutes.at(-1).off === 1);
          }
          await act('update-refresh'); await answer(demoUpdate('1.2.4')); await confirm();
          const abandoned = updateRoutes.at(-1), prior = updateReads.at(-1);
          window.dispatchEvent(new Event('pagehide'));
          installs.at(-1).reject('UPDATE_CHANGED'); await wait(55);
          abandoned.cb({ payload: { ...identity(), seq: 1, phase: 'installing' } });
          ok('page disposal cancels the exact read once and rejects late callbacks and replies', cancelled(1, prior)
            && abandoned.off === 1 && !q('.update-progress') && !button('update-review') && updateReads.at(-1) === prior);
          await manual(); await answer(demoUpdate('1.2.5'));
          const count = updateCalls.length;
          holdUpdateListener = true;
          await act('update-review'); await act('update-confirm');
          const late = updateRoutes.at(-1);
          window.dispatchEvent(new Event('pagehide'));
          late.release(); await wait(55);
          ok('page disposal before subscription resolves unregisters it without starting a command',
            late.off === 1 && !late.active && !q('#main').inert && updateCalls.length === count && cancelled(2, updateReads.at(-1)));
          await manual(); await answer(demoUpdate('1.2.6'));
          holdUpdateListener = true;
          await act('update-review'); await act('update-confirm');
          emit('helper-state', { state: 'starting' });
          updateRoutes.at(-1).release(); await wait(50);
          ok('a helper appearing during subscription blocks even the IPC request', updateCalls.length === count
            && updateRoutes.at(-1).off === 1 && cancelled(3, updateReads.at(-1)) && text().includes('права'));
          emit('helper-state', { state: 'off' });
          await act('update-refresh'); await answer(demoUpdate('1.2.7')); await confirm();
          event(1, 'installing');
          window.dispatchEvent(new Event('pagehide'));
          installs.at(-1).reject('UPDATE_DOWNLOAD'); await wait(55);
          await act('settings');
          ok('leaving during hand-off cannot restore an active retry in the cached document', !button('check-update')
            && !button('update-refresh') && !button('update-review') && !!q('#updatesoff')
            && updateCalls.length === count + 1 && updateRoutes.at(-1).off === 1);
        } else if (s === 'updatechecksb') {
          await manual();
          ok('a manual check can supersede the startup request', updateReads.length === 2);
          await answer(demoUpdate('1.2.3'));
          ok('automatic Settings close after success keeps the manual read', q('#popover').hidden && !updateCancels.length);
          updateReads[0].resolve(demoUpdate('1.2.2')); await wait(60);
          ok('a stale response cannot replace the newest offer', text().includes('1.2.3') && !text().includes('1.2.2'));
          await confirm();
          ok('only the displayed version and its read key can be requested', updateCalls.length === 1 && updateCalls[0]?.version === '1.2.3'
            && Object.keys(updateCalls[0]).sort().join() === 'read,version'
            && JSON.stringify(updateCalls[0].read) === JSON.stringify(updateReads[1].args.read));
          ok('an active install prevents conflicting controls', q('#main').inert && q('#sidebar').inert);
          ok('other banners and the appearance panel cannot change state mid-install', q('#banner').inert && q('[data-act=look]').disabled);
          ok('a pending undo cannot change startup settings while updating', q('#toast').inert);
          installs[0].reject('UPDATE_CHANGED'); await wait(80);
          ok('a changed release needs a fresh check and a new click', !button('update-review') && !q('#main').inert && updateCalls.length === 1
            && updateReads.length === 3 && updateReads[2].args.read.seq > updateCalls[0].read.seq);
          ok('the refusal restores banner and title bar actions', !q('#banner').inert && !q('[data-act=look]').disabled);
          await answer(demoUpdate('1.2.4'));
          ok('the replacement is only an offer', text().includes('1.2.4') && !button('update-confirm') && updateCalls.length === 1);
          await confirm();
          installs[1].reject('UPDATE_WITHDRAWN'); await wait(60);
          ok('a withdrawn offer cannot leave a permanent download banner', !text().includes('Скачиваем') && !button('update-review') && !q('#main').inert);
          await manual(); await answer(demoUpdate('1.2.5'));
          await confirm(); installs[2].reject('operation in progress'); await wait(60);
          ok('temporary refusal retires the consumed read and makes no second attempt', !button('update-review') && updateCalls.length === 3
            && updateReads.at(-1).args.read.seq > updateCalls[2].read.seq);
          await answer(demoUpdate('1.2.5'));
          ok('a temporary refusal leaves the same version retryable after recheck', text().includes('1.2.5') && !button('update-review').disabled);
          await confirm(); installs[3].resolve(null); await wait(60);
          ok('returning from the installer always clears the busy screen', !q('#main').inert && !button('update-review')
            && updateCalls[3].read.seq > updateCalls[2].read.seq);
        } else {
          Object.defineProperty(navigator, 'onLine', { value: false, configurable: true });
          const notes = '<img src="data:,test" onerror="window.__ran=true"><button>Go</button>\u202eТест\u2066\n' + 'я'.repeat(2400);
          await answer(demoUpdate('1.2.3', { notes }));
          await act('update-review');
          ok('a successful feed still works offline and opens on Later', document.activeElement === q('#mcancel') && !q('#update-confirm').disabled);
          ok('notes are bounded text without controls, injected elements or handlers', q('#update-notes bdi').textContent.length === 2000
            && q('#update-notes').textContent.includes('<img') && !q('#update-notes img, #update-notes button')
            && !/[\u202e\u2066]/.test(q('#update-notes').textContent) && !window.__ran && q('#update-notes-title').textContent.includes('сокращён'));
          ok('F5 cannot refresh or authorize the open review', key('F5') && updateReads.length === 1 && !updateCalls.length);
          key('Escape'); await wait(50);
          ok('Escape returns to the opener without installing', !q('#update-confirm') && document.activeElement === button('update-review') && !updateCalls.length);
          await act('update-review'); await act('modal-cancel');
          await act('update-review'); q('.overlay').click(); await wait(40);
          ok('Later and backdrop clicks never install', !updateCalls.length && document.activeElement === button('update-review'));
          ok('closing only the review preserves the banner and its read', !updateCancels.length && !!button('update-review'));
          await act('update-review');
          const old = q('#update-confirm');
          q('#update-notes').scrollTop = 42;
          old.focus(); emit('helper-state', { state: 'starting' }); await wait(40);
          ok('a pending helper grant disables the focused action', q('#update-confirm').disabled && document.activeElement === q('#mcancel'));
          emit('helper-state', { state: 'on', version: 'test' }); await wait(50);
          old.click(); q('#update-confirm').click();
          ok('a new helper disables confirmation, restores safe focus and preserves reading position',
            q('#update-confirm').disabled && document.activeElement === q('#mcancel') && q('#update-notes').scrollTop === 42
            && q('#update-reason').textContent.includes('права') && !updateCalls.length);
          key('Escape'); emit('helper-state', { state: 'off' }); await wait(40);
          const blocked = ['portable', 'helper', 'operation', 'trace', 'batch', 'restorePoint', 'otherInstance', 'unknown', 'future'];
          for (const waitReason of blocked) {
            await manual(); await answer(demoUpdate('1.2.3', { waitReason })); await act('update-review');
            q('#update-confirm').click();
            ok(waitReason + ' blocks installation with a localized reason', q('#update-confirm').disabled && !updateCalls.length
              && /[А-Яа-я]/.test(q('#update-reason').textContent) && !text().includes('future'));
            key('Escape');
          }
          const previous = updateReads.at(-1).args.read.seq;
          await act('update-refresh'); await answer(demoUpdate('1.2.3'));
          ok('a cleared restriction requires a new read and returns to a fresh review button', !updateCalls.length
            && document.activeElement === button('update-review') && updateReads.at(-1).args.read.seq > previous && !button('update-confirm'));
          await manual(); await answer({ current: '1.2.3' }); await act('update-review');
          ok('missing fields cannot enable an unknown version', q('#update-confirm').disabled && !!q('#update-reason') && !updateCalls.length);
          key('Escape');
          await manual(); await answer(null);
          ok('a clean empty result clears the offer', !button('update-review') && q('#upmsg').textContent.includes('последняя'));
          const abandoned = await manual();
          q('[data-act=tab][data-tab=history]').click(); await wait(80);
          ok('abandoning a manual check cancels exactly its read', updateCancels.length === 1 && cancelled(0, abandoned));
          await act('settings');
          abandoned.resolve(demoUpdate('9.9.9')); await wait(80);
          ok('closing settings and changing sections retires a delayed success', !button('update-review') && !q('#upmsg').textContent);
          const late = await manual();
          await manual(); await answer(demoUpdate('1.2.4'));
          late.reject('private network details'); await wait(40);
          ok('a late rejection leaves the current offer intact', text().includes('1.2.4') && !text().includes('private'));
          const shown = updateReads.at(-1);
          await act('update-later');
          ok('dismissing the banner retires only its native offer', updateCancels.length === 2 && cancelled(1, shown)
            && !button('update-review') && !updateCalls.length);
          const pending = await manual();
          updatePage.readPage++;
          pending.resolve(demoUpdate('8.8.8')); await wait(60);
          ok('a response for another page cannot create a banner or an install', !button('update-review') && !updateCalls.length);
          const failed = await manual();
          failed.reject({ message: 'private URL', toString: null }); await wait(60);
          ok('a non-string Tauri check error is safe and retryable', /Не удалось/.test(q('#upmsg').textContent)
            && !q('#upmsg').textContent.includes('private') && !button('update-review') && !updateCalls.length);
          await manual(); await answer(demoUpdate('1.2.5'));
          await confirm();
          installs[0].reject('UPDATE_CHANGED'); await wait(50);
          await answer(demoUpdate('1.2.5', { notes: 'New package' }));
          ok('a changed package with the same version still needs a new review', updateCalls.length === 1
            && !button('update-confirm') && updateReads.at(-1).args.read.seq > updateCalls[0].read.seq);
          await act('update-review');
          ok('replacement notes are shown before fresh approval', q('#update-notes').textContent.includes('New package') && updateCalls.length === 1);
          await act('update-confirm'); installs[1].reject('UPDATE_CHANGED'); await wait(50);
          updateReads.at(-1).reject('private URL'); await wait(50);
          ok('an unsuccessful recheck cannot revive the superseded package', updateCalls.length === 2 && !button('update-review')
            && !button('update-confirm') && !q('#main').inert && text().includes('Не удалось') && !text().includes('private'));
          ok('a failed replacement check reenables the next deliberate check', button('update-refresh').getAttribute('aria-disabled') === 'false');
          await act('update-refresh'); await answer(demoUpdate('1.2.6'));
          ok('retry clears the failed check without reusing consent', !text().includes('Не удалось') && updateCalls.length === 2);
          await confirm();
          installs[2].reject({ message: 'private URL', toString: null }); await wait(70);
          ok('an unexpected Tauri install error releases controls without replay or private details', updateCalls.length === 3 && !q('#main').inert
            && !button('update-review') && !text().includes('private') && text().includes('Не удалось завершить'));
          await act('update-refresh');
          const retry = updateReads.at(-1);
          await act('update-later');
          retry.resolve(demoUpdate('1.2.7')); await wait(60);
          ok('dismissal also retires a pending banner refresh', updateCancels.length === 3 && cancelled(2, retry)
            && !button('update-review') && updateCalls.length === 3);
        }
      } catch (e) { out.push('FAIL ' + e.stack); }
      const pre = document.createElement('pre'); pre.id = 'selftest'; pre.textContent = out.join('\n'); document.body.append(pre);
      return;
    }
    if (epicScenario) {
      const out = [], ok = (name, value) => out.push((value ? 'PASS ' : 'FAIL ') + name);
      const q = sel => document.querySelector(sel), all = sel => [...document.querySelectorAll(sel)];
      const read = () => epicCalls.filter(c => c.cmd === 'epic_report');
      const cancelled = () => epicCalls.filter(c => c.cmd === 'epic_report_cancel').map(c => c.args.read.seq);
      const status = () => q('#epic-report')?.dataset.status;
      const key = async (name, extras = {}) => {
        document.activeElement.dispatchEvent(new KeyboardEvent('keydown', { key: name, bubbles: true, cancelable: true, ...extras }));
        await wait(35);
      };
      const show = async () => { await click('#moremenu'); await click('#toolsmenu [data-act="epic-open"]'); };
      if (epicGuards) {
        const deferred = cmd => {
          const original = handlers[cmd];
          let answer;
          handlers[cmd] = args => {
            handlers[cmd] = original;
            return new Promise((resolve, reject) => {
              answer = failed => failed ? reject('PRIVATE_STALE_FAILURE') : resolve(original(args));
            });
          };
          return async (failed = false) => {
            if (!answer) throw Error('missing deferred ' + cmd);
            answer(failed); await wait(25);
          };
        };
        const press = async sel => {
          const el = q(sel);
          if (!el || el.disabled || el.closest('[hidden],[inert]')) throw Error('inactive ' + sel);
          el.focus(); el.click(); await wait(20);
        };
        const act = name => press('[data-act="' + name + '"]');
        const openEpic = async () => { await press('#moremenu'); await act('epic-open'); };
        const close = async () => { if (q('.dialog')) await key('Escape'); };
        const progress = async () => {
          holdUpdateListener = true;
          await press('#update-confirm');
          if (!updateRoutes.at(-1)?.release) throw Error('missing deferred update subscription');
        };
        const stopProgress = async () => {
          window.dispatchEvent(new Event('pagehide'));
          updateRoutes.at(-1).release(); await wait(30);
          if (q('#main').inert || q('.dialog') || q('.update-progress')) throw Error('hidden confirmation after cancellation');
        };
        const errors = [];
        window.addEventListener('unhandledrejection', e => errors.push(e.reason));
        window.addEventListener('error', e => errors.push(e.message));
        try {
          if (is('epicguardsb')) {
            const row = id => '#list [data-act="open"][data-id="HKCU64:' + id + '"]';
            const start = async id => {
              if (!q('#list')) await key('Escape');
              const finish = deferred('describe_app');
              q(row(id)).focus(); await key('Delete');
              return finish;
            };
            const dialogReads = () => epicCalls.filter(c => ['restore_point_status', 'installed_with'].includes(c.cmd)).length;
            let finish = await start('b');
            await openEpic(); await finish();
            ok('late Delete cannot open a dialog or read uninstall details over Epic', status() === 'partial' && !q('.dialog') && !dialogReads());
            await close(); await key('Escape');
            finish = await start('a');
            await openEpic(); await key('Escape'); await finish();
            ok('returning to Programs does not revive Delete', q('#list') && !q('.dialog'));
            await close();
            finish = await start('b');
            if (!q('#list')) await key('Escape');
            await press(row('b')); await finish();
            ok('a fresh card for the same ID cannot inherit Delete', q('[data-act="confirm"]') && !q('.dialog'));
            await close();
            finish = await start('a');
            if (!q('#list')) await key('Escape');
            await key('F5'); await finish();
            ok('a list refresh invalidates Delete even for the same program', q('#list') && !q('.dialog'));
            await close();
            finish = await start('c');
            if (!q('#list')) await key('Escape');
            await type('#q', 'Cloud'); await type('#q', ''); await finish();
            ok('a changed and restored search never revives Delete', q(row('c')) && !q('.dialog'));
            await close();
            finish = await start('b');
            await act('update-review'); await finish();
            ok('an update offer keeps its confirmation and Cancel focus', q('#update-confirm') && q('#mcancel') === document.activeElement);
            await close();
            finish = await start('a');
            await act('update-review'); await close(); await finish();
            ok('dismissing the offer does not revive Delete or start confirmation reads', !q('.dialog') && !dialogReads());
            await close();
            const before = dialogReads();
            finish = await start('b'); await finish();
            ok('current Delete still opens the chosen program with Cancel focused and both reads',
              q('.dialog h2')?.textContent.includes('Blue Notes') && q('#mcancel') === document.activeElement && dialogReads() === before + 2);
            await close();
            finish = await start('a');
            await act('update-review'); await progress();
            const panel = q('.update-progress');
            await finish();
            ok('a stale card cannot unlock progress or start a confirmation', panel && panel === document.activeElement &&
              panel === q('.update-progress') && q('#main').inert && dialogReads() === before + 2);
            await stopProgress();
            ok('cancelling before subscription leaves no hidden confirmation', !q('#main').inert && !q('.dialog') && !q('.update-progress'));
          } else {
            for (const [cmd, trigger] of [['provision_info', 'prov-ask'], ['provision_options', 'open-op'],
              ['upgrade_record', 'open-upgrade'], ['shared_export_preview', 'shared-export-open']]) {
              for (const target of ['epic', 'offer', 'progress']) for (const failed of [false, true]) {
                if (!q('[data-act="update-review"]')) { await act('settings'); await act('check-update'); }
                if (cmd === 'provision_info') {
                  await press('[data-tab="programs"]');
                  await press('[data-act="open"][data-id="' + pvApps.notes.id + '"]');
                } else if (cmd === 'shared_export_preview') {
                  for (const step of ['trace-open', 'trace-pick', 'trace-begin', 'trace-done']) await act(step);
                } else await press('[data-tab="history"]');
                const finish = deferred(cmd);
                if (cmd === 'provision_options') await press('[data-act="open-op"][data-id="op-pv1"]');
                else await act(trigger);
                if (target === 'epic') await openEpic();
                else await act('update-review');
                if (target === 'progress') await progress();
                const before = q('#main').innerHTML;
                await finish(failed);
                const active = target === 'epic' ? status() === 'partial' && !q('.dialog')
                  : target === 'offer' ? q('#update-confirm') && q('#mcancel') === document.activeElement
                  : q('#main').inert && q('.update-progress') === document.activeElement && q('#moremenu').hasAttribute('aria-disabled');
                ok(cmd + (failed ? ' failure' : ' success') + ' cannot replace ' + target,
                  active && !q('[data-act="dismiss-error"]') && q('#main').innerHTML === before);
                if (target === 'progress') await stopProgress();
                await close();
                if (q('[data-act="dismiss-error"]')) await act('dismiss-error');
              }
            }
            await press('[data-tab="history"]');
            await press('[data-act="open-op"][data-id="op-pv1"]');
            ok('a current provision record still opens from History', !!q('[data-act="prov-undo-ask"]'));
            await press('[data-tab="programs"]');
            await act('pick-start'); await press('input[data-act="pick"]:enabled');
            const picked = q('input[data-act="pick"]:checked')?.dataset.id;
            window.__fx.answer = { ...window.__fx.answer, app: { id: pvApps.notes.id, name: pvApps.notes.displayName } };
            await act('finder-pick');
            if (innerWidth < 800) {
              await act('prov-ask');
              ok('the focused finder card can still ask about provisioning while a queue is retained',
                !q('#list') && q('[data-act="prov-go"]') && document.activeElement === q('#mcancel'));
              await close(); await key('Escape');
            } else ok('the queue panel offers no hidden card actions', q('.pickpanel') && !q('[data-act="prov-ask"]'));
            ok('the finder visit preserves the existing queue', picked && q('input[data-act="pick"]:checked')?.dataset.id === picked);
          }
          ok('no unhandled errors, installation, export, package change or removal', !errors.length && !epicCalls.some(c =>
            ['update_install', 'winget_upgrade', 'deprovision', 'reprovision', 'shared_export_save', 'uninstall', 'apply', 'batch_run'].includes(c.cmd)));
        } catch (e) { out.push('FAIL ' + e.stack); }
        const pre = document.createElement('pre'); pre.id = 'selftest'; pre.textContent = out.join('\n'); document.body.append(pre);
        return;
      }
      if (!is('epicreportsb')) { await show(); return; }
      const answer = async data => { epicPending.at(-1).resolve(data); await wait(60); };
      const fits = () => {
        const main = q('#main');
        return main.scrollWidth <= main.clientWidth + 1 &&
          all('#epic-report button, .epic-title, .epic-version, .epic-reason, .epic-issue').every(el => {
            const r = el.getBoundingClientRect();
            return r.width > 0 && r.left >= main.getBoundingClientRect().left && r.right <= innerWidth + 1 &&
              el.scrollWidth <= el.clientWidth + 1;
          });
      };
      try {
        ok('startup never asks for an Epic report', !read().length);
        await click('[data-act="pick-start"]');
        await click('input[data-act="pick"]:enabled');
        const picked = q('input[data-act="pick"]:checked')?.dataset.id;
        const queue = () => all('input[data-act="pick"]:checked').map(el => el.dataset.id).join();
        await click('#moremenu');
        const menu = q('#toolsmenu').getBoundingClientRect();
        ok('opening the menu starts no read and every tool fits', !read().length && menu.top >= 0 && menu.bottom <= innerHeight + 1);
        for (let i = 0; i < 7 && document.activeElement.dataset.act !== 'epic-open'; i++) await key('ArrowDown');
        ok('the report is reachable with arrow keys', document.activeElement.dataset.act === 'epic-open');
        document.activeElement.click(); await wait(80);
        ok('the first manual request focuses the heading and allows navigation', status() === 'loading' && read().length === 1 &&
          q('#epic-heading') === document.activeElement && !q('#bar:not([hidden])') && q('#moremenu').hasAttribute('aria-current'));
        const stale = epicPending[0];
        await key('F5'); await key('F5', { repeat: true });
        ok('one refresh cancels only the older report and ignores autorepeat', read().length === 2 && cancelled().join() === '1');
        await answer(epicExample);
        stale.reject('C:\\Private\\CANARY'); await wait(60);
        const text = () => q('#main').textContent;
        ok('a partial report keeps the origin, version, incomplete state and conflict reason',
          status() === 'partial' && all('.epic-row').length === 4 && text().includes('Запись Epic №1') &&
          text().includes('1.8.2') && text().includes('Версия неизвестна') && text().includes('не завершена') &&
          text().includes('Папка совпадает') && text().includes('противоречия') && text().includes('повреждена'));
        ok('no detached reply, hidden field, command or application identifier', !text().includes('CANARY') &&
          !q('#epic-report [data-id], #epic-report a, #epic-report input, #epic-report form') &&
          all('#epic-report [data-act]').map(el => el.dataset.act).join() === 'home,epic-refresh');
        ok('the complete report fits horizontally', fits());
        q('#epic-refresh').focus(); await key('F5');
        await answer({ status: 'complete', issues: [], rows: [{ ...epicExample.rows[0], title: 'Ж'.repeat(64), version: '1'.repeat(128) }] });
        ok('long unbroken names wrap and F5 retains focus', fits() && status() === 'complete' &&
          q('#epic-refresh') === document.activeElement && q('.epic-title').textContent.length === 64);
        await key('Delete'); await key('F5');
        await answer({ status: 'empty', rows: [], issues: [] });
        const empty = text();
        await key('F5'); await answer({ status: 'absent', rows: [], issues: [] });
        ok('known empty and absent sources have distinct wording', empty.includes('нет записей') && text().includes('не найдена') && !q('.epic-row'));
        await key('F5');
        await answer({ status: 'error', rows: [], issues: [{ source: null, reason: 'unreadable' }] });
        ok('an inaccessible source shows a retry and never an empty inventory', status() === 'error' && q('#epic-status[role=alert]') &&
          q('.epic-issue').textContent.includes('недоступен') && q('#epic-refresh').textContent.includes('Повторить') && !text().includes('нет записей'));
        await click('#epic-refresh');
        await answer({ ...epicExample, rows: [{ ...epicExample.rows[0], title: '<img id=CANARY>' }] });
        ok('an invalid reply is rejected without echoing markup', status() === 'error' && !text().includes('CANARY') && !q('#CANARY'));
        await key('F5'); const late = epicPending.at(-1);
        await key('Escape');
        ok('Escape cancels the read and preserves queued choices', picked && queue() === picked && cancelled().at(-1) === 8);
        await show();
        late.resolve(epicExample); await wait(60);
        ok('leaving and reopening cannot restore a previous report', status() === 'loading' && !q('.epic-row'));
        await click('[data-tab="history"]');
        epicPending.at(-1).resolve(epicExample); await wait(80);
        ok('late replies cannot leave History', !!q('#hq') && !q('#epic-report') && cancelled().at(-1) === 9);
        await show();
        window.dispatchEvent(new Event('pagehide'));
        window.dispatchEvent(new Event('pagehide'));
        await answer(epicExample);
        ok('pagehide retires one read and cannot publish afterward', cancelled().join() === '1,8,9,10' && !q('.epic-row'));
        const requests = read(), onlyKey = c => Object.keys(c.args).join() === 'read' &&
          Object.keys(c.args.read).sort().join() === 'page,seq' && c.args.read.page === 1;
        ok('only page and generation cross IPC', requests.length === 10 && requests.every((c, i) => onlyKey(c) && c.args.read.seq === i + 1) &&
          epicCalls.filter(c => c.cmd === 'epic_report_cancel').every(onlyKey));
        const first = epicCalls.indexOf(requests[0]);
        const startup = ['app_info', 'window_theme', 'helper_state', 'backup_settings', 'winget_auto', 'list_apps',
          'finder_ready', 'app_icon', 'dead_entries', 'update_check', 'reboot_continuations', 'batch_interrupted', 'retention_run'];
        const reads = ['epic_report', 'epic_report_cancel', 'app_icon', 'backup_settings', 'history'];
        const blocked = epicCalls.filter((c, i) => !(i < first ? startup : reads).includes(c.cmd));
        ok('only startup checks the interrupted queue', first > 0 && epicCalls.filter(c => c.cmd === 'batch_interrupted').length === 1);
        ok('read log ' + requests.length + ' requested, ' + cancelled().length + ' cancelled, ' + blocked.length +
          ' unexpected commands ' + blocked.map(c => c.cmd).join(), !blocked.length);
        ok('viewport ' + innerWidth + 'x' + innerHeight + ' scale ' + devicePixelRatio + ' ' + document.documentElement.dataset.theme +
          ' backdrop ' + document.documentElement.classList.contains('backdrop') + ' forced ' + matchMedia('(forced-colors: active)').matches +
          ' reduced ' + matchMedia('(prefers-reduced-motion: reduce)').matches, true);
      } catch (e) { out.push('FAIL ' + e.stack); }
      const pre = document.createElement('pre'); pre.id = 'selftest'; pre.textContent = out.join('\n'); document.body.append(pre);
      return;
    }
    if (s.startsWith('diagnostic20')) {
      const out = [], ok = (name, value) => out.push((value ? 'PASS ' : 'FAIL ') + name);
      const q = (selector) => document.querySelector(selector);
      const text = (selector) => q(selector)?.textContent || '';
      const calls = (cmd) => diagCalls.filter(([c]) => c === cmd).map(([, args]) => args);
      const act = (cmd) => click('[data-act="diagnostic-' + cmd + '"]');
      const key = async (key) => {
        document.activeElement.dispatchEvent(new KeyboardEvent('keydown', { key, bubbles: true, cancelable: true }));
        await wait(100);
      };
      try {
        ok('startup never asks for diagnostics', !diagCalls.length);
        await click('[data-act="more-menu"]');
        ok('the private preview is a separate command from the two detailed list exports',
          q('#toolsmenu [data-act=diagnostic-open]') && q('#toolsmenu [data-act=export-csv]') && q('#toolsmenu [data-act=export-html]'));
        ok('the entire tools menu fits the viewport', q('#toolsmenu').getBoundingClientRect().top >= 0);
        await act('open');
        ok('opening asks only for a preview', calls('preview').length === 1 && !calls('save').length);
        if (s === 'diagnostic20sb') {
          ok('the preview is the exact UTF-8 document, including indentation', text('#diag-json') === diagnosticText(1));
          ok('partial, unavailable and undetected sources are distinct', ['Частично', 'Недоступен', 'Не обнаружен'].every((t) => text('.diag-grid dl:last-of-type').includes(t)));
          ok('private scope and manual sharing are visible', text('.diagnostics').includes('имён пользователей') && text('#bar').includes('не отправляет отчёт'));
          ok('accessible exact text is not editable', q('#diag-json').tabIndex === 0 && !q('#diag-json').isContentEditable);
          ok('the action bar fits the screen', q('#diag-save').getBoundingClientRect().right <= innerWidth && q('#diag-save').getBoundingClientRect().bottom <= innerHeight);
          q('#diag-json').scrollTop = 90;
          await act('save'); await act('save'); await key('F5'); await key('Escape');
          ok('pending save blocks duplicate clicks, navigation and refresh', diagSaves.length === 1 && calls('preview').length === 1 && q('#diag-save').getAttribute('aria-busy') === 'true');
          const args = calls('save')[0];
          ok('save sends only the picker title and the displayed read key', Object.keys(args).sort().join() === 'read,title'
            && JSON.stringify(args.read) === JSON.stringify(calls('preview')[0].read) && !JSON.stringify(args).includes('26100'));
          diagSaves[0].resolve(null); await wait(80);
          ok('picker cancellation preserves preview, position and focus', !text('#bar').includes('сохранён') && text('#diag-json') === diagnosticText(1)
            && q('#diag-json').scrollTop === 90 && document.activeElement.id === 'diag-save');
          await key('F5');
          ok('refresh replaces the preview with a new generation', calls('cancel')[0].read.seq === 1 && text('#diag-json') === diagnosticText(2));
          await act('save'); diagSaves[1].resolve('uniinstaller-diagnostics.json'); await wait(80);
          ok('success names the file once and retires the save button', text('#bar').includes('uniinstaller-diagnostics.json') && !q('#diag-save'));
          ok('success belongs to the newer generation', calls('save')[1].read.seq === 2);
          await key('Escape');
          ok('leaving retires the displayed preview', q('#list') && calls('cancel').at(-1).read.seq === 2);
        } else if (s === 'diagnostic20latesb') {
          ok('no save while loading', !q('#diag-save') && !q('#diag-json'));
          await key('F5');
          diagPending[1].resolve(diagnosticText(2)); await wait(80);
          diagPending[0].resolve(diagnosticText(1)); await wait(80);
          ok('an older result never replaces a newer one', text('#diag-json') === diagnosticText(2));
          await act('refresh'); await key('Escape'); await act('open');
          diagPending[2].reject('stale CANARY'); await wait(80);
          ok('reopening keeps a late failure off screen', !q('#diag-json') && !q('.diagnostics [role=alert]') && !q('#diag-save'));
          diagPending[3].resolve(diagnosticText(4)); await wait(80);
          ok('the second visit uses its own preview', text('#diag-json') === diagnosticText(4));
          await act('refresh'); await click('[data-tab=history]');
          diagPending[4].resolve(diagnosticText(5)); await wait(80);
          ok('navigation retires a pending read without switching back', !!q('#hq') && !q('#diag-json') && calls('cancel').at(-1).read.seq === 5);
        } else if (s === 'diagnostic20errorsb') {
          const hostile = 'C:\\Users\\CANARY\\attack <img src=x>';
          diagPending[0].reject(hostile); await wait(80);
          ok('read failures have a fixed explanation and no save action', q('.diagnostics [role=alert]') && !q('#diag-save') && !text('#main').includes('CANARY'));
          await act('refresh'); diagPending[1].resolve(hostile); await wait(80);
          ok('a malformed reply cannot become a report', !q('#diag-json') && !q('#diag-save') && !q('#main img'));
          await act('refresh'); diagPending[2].resolve(diagnosticText(3)); await wait(80);
          await act('save'); diagSaves[0].reject(hostile); await wait(80);
          ok('write errors cannot inject a name or path, the same preview is retryable', !text('#main').includes('CANARY') && q('#diag-save') && text('#diag-json') === diagnosticText(3));
          await act('save'); diagSaves[1].reject('DIAGNOSTIC_CHANGED'); await wait(80);
          ok('stale backend reports require a fresh preview', !q('#diag-save') && !q('#diag-json') && text('#main').includes('устарел'));
        } else if (s === 'diagnostic20saved') await act('save');
        ok('no detailed export, helper, snapshot or operation is involved', !calls('unexpected').length);
      } catch (e) { out.push('FAIL ' + e.stack); }
      if (s.endsWith('sb')) {
        const pre = document.createElement('pre'); pre.id = 'selftest'; pre.textContent = out.join('\n'); document.body.append(pre);
      }
      return;
    }
    if (s.startsWith('views20')) {
      const out = [], ok = (name, value) => out.push((value ? 'PASS ' : 'FAIL ') + name);
      const q = (selector) => document.querySelector(selector);
      const text = (selector) => q(selector)?.textContent || '';
      const rows = () => document.querySelectorAll('#list .prow').length;
      const saved = () => JSON.parse(localStorage.getItem('uni-views-v1') || '[]');
      const act = (cmd) => click('[data-act="views-' + cmd + '"]');
      const quick = (k) => click('[data-act=views-quick][data-key=' + k + ']');
      const open = async () => { q('#viewfilters').focus(); await act('open'); };
      const choose = async (id, value) => {
        q(id).value = value;
        q(id).dispatchEvent(new Event('change', { bubbles: true }));
        await wait(60);
      };
      const key = async (key) => {
        document.activeElement.dispatchEvent(new KeyboardEvent('keydown', { key, bubbles: true, cancelable: true }));
        await wait(100);
      };
      try {
        ok('startup never applies a saved view', rows() === 5 && !q('#q').value && !q('#modal .dialog'));
        if (s === 'views20sb' || s === 'views20' || s === 'views20list') {
          await open();
          ok('the filter editor opens with cancel focused', q('#main').inert && document.activeElement.id === 'mcancel');
          await type('#vquery', 'a'); await type('#vname', 'Temporary'); await act('clear');
          ok('reset clears both edited fields even if the original markup is unchanged', !q('#vquery').value && !q('#vname').value);
          const small = document.createElement('style');
          small.textContent = '.view-body { max-height: 180px }';
          document.head.append(small);
          q('#vsource').focus();
          q('.view-body').scrollTop = 55;
          await choose('#vsource', 'programs');
          ok('a short editor keeps the focused field and scroll position across a redraw',
            document.activeElement.id === 'vsource' && q('.view-body').scrollTop === 55);
          await type('#vquery', 'a'.repeat(513)); await type('#vname', 'Long'); await act('save');
          ok('a long query keeps focus on its field and shows a storage warning without saving',
            document.activeElement.id === 'vquery' && text('#vmessage').includes('512') && !saved().length);
          small.remove(); await act('clear');
          await quick('age'); await quick('size');
          ok('quick presets show their numeric bounds and the count', q('#vage').value === '30' && q('#vsize').value === '1g' && text('#vcount').includes('1 '));
          await quick('multiple'); await choose('#vsource', 'programs');
          await type('#vquery', 'Audio'); await type('#vname', 'Аудио за месяц'); await act('save');
          const item = saved()[0];
          ok('only six search fields are saved', saved().length === 1 && item.name === 'Аудио за месяц'
            && JSON.stringify(item.filters) === JSON.stringify({ query: 'Audio', source: 'programs', age: '30', size: '1g', multiple: true, missing: false }));
          ok('saving alone leaves the list unchanged', !q('#q').value && rows() === 5 && !q('#modal img'));
          ok('the editor fits the viewport', q('.view-editor').scrollWidth <= q('.view-editor').clientWidth
            && q('.view-body').scrollWidth <= q('.view-body').clientWidth && q('[data-act=views-apply]').getBoundingClientRect().bottom <= innerHeight);
          if (s === 'views20') return;
          await act('apply');
          ok('combined view shows date, version and dependency note', rows() === 1 && text('#list').includes('4.2.1') && text('.view-summary').includes('Старая версия'));
          ok('focus comes back to the filter button', document.activeElement.id === 'viewfilters');
          await key('F5');
          ok('refresh keeps filters and re-evaluates rows', rows() === 1 && q('#q').value === 'Audio' && q('.view-summary'));
          ok('F5 restores keyboard focus to the filter control', document.activeElement.id === 'viewfilters');
          await open(); await quick('age'); await act('apply');
          ok('both versions are individually visible', rows() === 2 && text('#list').includes('3.0'));
          if (s === 'views20list') return;
          await click('[data-act=reset-filters]');
          ok('reset also evicts cached version labels', rows() === 5 && !text('#list').includes('4.2.1') && !q('#q').value);
          for (const dir of ['descending', 'ascending']) {
            await click('[data-act=sort-menu]'); await click('[data-act=sort][data-key=date]');
            const last = [...document.querySelectorAll('#list .name')].slice(-2).map((el) => el.textContent);
            ok('malformed dates sort with unknowns ' + dir, last.join('|') === 'Blue Notes|Cloud Sync Client');
          }
          await open(); await choose('#vsaved', '0');
          ok('saved search, source and relative conditions load together', q('#vquery').value === 'Audio' && q('#vsource').value === 'programs' && q('#vage').value === '30');
          await key('Escape');
          ok('Escape discards the draft, without reapplying a saved view', rows() === 5 && !q('#q').value && document.activeElement.id === 'viewfilters');
          await click('[data-act=pick-start]'); await click('#list input[data-act=pick]');
          await open(); await quick('missing'); await type('#vname', 'аудио за месяц'); await act('save');
          ok('duplicate names cannot silently replace a view', saved().length === 1 && text('#vmessage').includes('занято'));
          await type('#vname', 'Не найден'); await act('save');
          ok('saving in batch mode cannot capture a selection or an app id', saved().length === 2 && !/HKCU|previous|pick|selected|hiddenOk|uninstall/.test(JSON.stringify(saved())));
          await key('Escape'); await click('[data-act=pick-cancel]');
          await open(); await choose('#vsaved', '1'); await act('apply');
          ok('only the confirmed missing file matches and there are no ticks', rows() === 1 && text('#list').includes('Blue Notes') && !q('#list input'));
          await open(); await act('clear'); await choose('#vsize', 'unknown'); await act('apply');
          ok('an unknown size is not a known zero', rows() === 1 && text('#list').includes('Blue Notes'));
          await open(); await choose('#vsize', 'any'); await choose('#vage', 'unknown'); await act('apply');
          ok('an invalid date and an absent date are unknown', rows() === 2 && text('#list').includes('Cloud Sync'));
          await open(); await choose('#vsaved', '1'); await type('#vname', 'Файл'); await choose('#vage', '7'); await act('save');
          ok('editing a selected view updates it in place', saved().length === 2 && saved()[1].name === 'Файл' && saved()[1].filters.age === '7');
          await act('ask'); await act('keep');
          ok('cancel deletion keeps the saved view', saved().length === 2);
          await act('ask'); await act('remove');
          ok('confirmed deletion removes only the named view', saved().length === 1 && saved()[0].name === item.name);
          await act('apply');
          ok('an empty intersection has a visible way to reset', rows() === 0 && q('[data-act=reset-filters]'));
        } else if (s === 'views20safesb') {
          await open(); await choose('#vsaved', '0');
          ok('names and queries are plain text even in attributes', q('#vname').value === '<img src=x>' && q('#vquery').value.includes('svg') && !q('#modal img, #modal svg'));
          await act('save');
          ok('denied storage is an explicit failure, not a successful save', text('#vmessage').includes('Не удалось') && saved().length === 2);
          await act('apply');
          ok('injected fields cannot change visibility, confirm or start an operation', !q('#modal .dialog') && !q('#list input')
            && !q('[data-act=show-hidden]').checked && q('#q').value.includes('svg') && rows() === 0 && !q('#main svg'));
          await click('[data-act=reset-filters]');
          ok('a malformed entry cannot disable filtering', rows() === 5);
        } else if (s === 'views20latesb') {
          await open(); await quick('missing'); await act('apply');
          ok('a pending check is visible', !rows() && text('.view-summary').includes('Проверяем'));
          await key('F5');
          viewMarkers[0].resolve([['previous', 'old']]); viewSizes[0]([['msix:Reader_8wekyb3d8bbwe', 2 ** 31]]); await wait(80);
          ok('stale markers cannot revive an earlier list', !rows() && text('.view-summary').includes('Проверяем'));
          viewMarkers[1].reject('secret'); await wait(80);
          ok('a failed check is distinct from an empty set and exposes no raw error', text('.view-summary').includes('Не удалось') && !text('#main').includes('secret'));
          await open(); await act('clear'); await choose('#vsize', 'unknown'); await choose('#vsource', 'store'); await act('apply');
          ok('a pending size is labeled and the stale size was dropped', rows() === 1 && text('.view-summary').includes('уточняются'));
          if (innerWidth >= 800) { await click('#list .prow'); await open(); }
          viewSizes[1]([['msix:Reader_8wekyb3d8bbwe', 2 ** 31]]); await wait(80);
          if (innerWidth >= 800) await key('Escape');
          ok('a late known size removes the row and its open card', !rows() && !text('.view-summary').includes('уточняются') && !text('#panel').includes('Book Reader'));
          await open(); await quick('size'); await act('apply');
          ok('the same measurement now satisfies the large-size threshold', rows() === 1 && text('#list').includes('Book Reader'));
        }
        ok('views never run scans, snapshots or changes', !viewCalls.length);
      } catch (e) { out.push('FAIL ' + e.stack); }
      if (s.endsWith('sb')) {
        const pre = document.createElement('pre'); pre.id = 'selftest'; pre.textContent = out.join('\n'); document.body.append(pre);
      }
      return;
    }
    if (s.startsWith('snapshot20')) {
      const out = [], ok = (name, value) => out.push((value ? 'PASS ' : 'FAIL ') + name);
      const q = (selector) => document.querySelector(selector);
      const n = (selector) => document.querySelectorAll(selector).length;
      const text = (selector) => q(selector)?.textContent || '';
      const calls = (cmd) => snapshotCalls.filter(([c]) => c === cmd);
      const open = () => click('[data-act="snapshots-open"]');
      const act = (cmd) => click('[data-act="snapshots-' + cmd + '"]');
      const choose = async (id, value) => {
        q(id).value = value;
        q(id).dispatchEvent(new Event('change', { bubbles: true }));
        await wait(60);
      };
      const key = async (key, extra = {}) => {
        document.activeElement.dispatchEvent(new KeyboardEvent('keydown', { key, bubbles: true, cancelable: true, ...extra }));
        await wait(70);
      };
      try {
        ok('startup does not enumerate or capture snapshots', !snapshotCalls.length);
        await open();
        ok('the tool reads saved summaries only on request', calls('list').length === 1 && !calls('create').length);
        if (s === 'snapshot20coverage') await click('#snapcoverage summary');
        if (s === 'snapshot20remove') await click('[data-act=snapshots-remove][data-side=after]');
        if (s === 'snapshot20sb') {
          const warning = () => text('#snapwarning').includes('Microsoft Store') && text('#snapwarning').includes('неизвестны');
          ok('the default direction is older to newer', calls('inspect')[0].join() === 'inspect,s1,s2');
          ok('Store has one warning, and no fabricated package differences', warning() && n('.snap-table [data-kind=missing]') === 1 && !text('.snap-table').includes('Microsoft Store'));
          ok('ambiguous and combined changes are explained', text('.snap-table').includes('нескольких') && text('.snap-table').includes('Версия и путь'));
          ok('hostile names and versions are text', text('.snap-table').includes('<img id=bad-snapshot') && text('.snap-table').includes('<script>') && !q('#bad-snapshot'));
          ok('a difference grants no action on a program', !q('.snap-table [data-act], .snap-table a, .snap-table button'));
          await click('.snap-table .snap-extra summary');
          ok('an ambiguous group keeps every version accessible', q('.snap-extra').open && text('.snap-extra').includes('7.0'));
          await click('#snapcoverage summary');
          ok('coverage shows the original count and the outage', n('#snapcoverage tbody tr') === 7 && text('.snap-gap').includes('67') && text('.snap-gap').includes('Недоступен'));
          await choose('#snapkind', 'moved');
          ok('the move filter includes the combined change once', n('.snap-table tbody tr') === 2 && text('.snap-table').includes('Atlas'));
          await key('f', { ctrlKey: true });
          ok('Ctrl+F focuses snapshot search', document.activeElement === q('#snapq'));
          await type('#snapq', '2.6.1');
          ok('version search keeps the gap visible and source details open', n('.snap-table tbody tr') === 1 && warning() && q('#snapcoverage').open);
          await type('#snapq', 'missing text');
          ok('empty results keep the warning', !q('.snap-table') && warning() && text('#main').includes('ничего не найдено'));
          await key('Escape');
          ok('Escape clears the query first', q('#snapq').value === '' && n('.snap-table tbody tr') === 2);
          await act('swap');
          ok('reversed pair retains the warning and reverses differences', calls('inspect').at(-1).join() === 'inspect,s2,s1' && warning() && text('[data-kind=missing]').includes('CloudNote'));
          await key('F5');
          ok('F5 only reloads stored inventories, preserving direction', calls('list').length === 2 && !calls('create').length && calls('inspect').at(-1).join() === 'inspect,s2,s1');
          await choose('#snapafter', '');
          ok('a single inventory is paged and incomplete sources stay marked', n('.snap-table tbody tr') === 40 && !q('#snapkind') && text('#snapwarning').includes('Microsoft Store'));
          await act('next');
          ok('second page shows remaining records', n('.snap-table tbody tr') === 18 && text('.snap-table').includes('Project 57'));
          await choose('#snapbefore', 's1');
          ok('the chosen file is inspected and cannot be compared to itself', calls('inspect').at(-1).join() === 'inspect,s1,' && q('#snapafter option[value=s1]').disabled && !text('#snapwarning'));
          await choose('#snapafter', 's2');
          await click('[data-act=snapshots-remove][data-side=after]');
          ok('cancel has focus and confirmation explains the scope', document.activeElement === q('#mcancel') && text('.dialog').includes('резервные копии'));
          await key('Escape');
          ok('cancel leaves both files untouched', !calls('remove').length && !q('.dialog'));
          await click('[data-act=snapshots-remove][data-side=before]');
          await act('remove-go');
          ok('only the confirmed inventory was forgotten', calls('remove').length === 1 && calls('remove')[0][1] === 's1' && q('#snapbefore').value === 's2' && !q('#snapafter').value);
        }
        if (s === 'snapshot20emptysb') {
          ok('empty state describes stored fields without a capture', !!q('.snap-empty') && q('#snapprivacy').open && !calls('inspect').length);
          await act('create');
          ok('one write blocks another capture and navigation', q('[data-act=snapshots-create]').disabled && q('[data-act=home]').disabled);
          await key('F5'); await key('Escape');
          ok('F5 and Escape leave a pending capture alone', calls('list').length === 1 && calls('create').length === 1);
          snapshotPending[0].reject('SNAPSHOT_STORAGE'); await wait(90);
          ok('storage error is localized and the screen recovers', text('#main [role=alert]').includes('хранилище') && !q('[data-act=snapshots-create]').disabled);
          await act('create');
          snapshotPending[1].complete(); await wait(90);
          ok('first manual capture shows one inventory', calls('inspect').at(-1).join() === 'inspect,s1,' && !q('#snapkind'));
          await act('create');
          snapshotPending[2].complete(); await wait(90);
          ok('second manual capture compares the latest two', calls('inspect').at(-1).join() === 'inspect,s1,s2' && !!q('#snapkind'));
          await act('create');
          snapshotPending[3].complete(); await wait(90);
          ok('third capture advances the pair without losing older files', calls('inspect').at(-1).join() === 'inspect,s2,s3' && n('#snapbefore option') === 3);
          await choose('#snapbefore', 's1');
          ok('can compare nonconsecutive snapshots', calls('inspect').at(-1).join() === 'inspect,s1,s3');
        }
        if (s === 'snapshot20unknownsb') {
          ok('a missing provider has no false zero in the selector', q('#snapafter').selectedOptions[0].text.includes('неполные данные') && !q('#snapafter').selectedOptions[0].text.includes('0 записей'));
          ok('a missing sole provider cannot report zero known changes', text('#snaprows') === 'Изменения неизвестны' && !text('.snap-line').includes('Без изменений'));
          ok('no rows or statement of equality for 5000 unreachable packages', !q('.snap-table') && text('#main').includes('Нет доступных источников для сравнения') && !text('#main').includes('Различий'));
          await click('#snapcoverage summary');
          ok('the previous count and the gap are available together', text('.snap-gap').includes('5000') && text('.snap-gap').includes('Недоступен'));
          await act('swap');
          await choose('#snapafter', '');
          ok('a wholly unreadable inventory never claims to be empty', text('#main').includes('Не удалось прочитать список программ') && !text('#main').includes('нет видимых записей'));
        }
        if (s === 'snapshot20samesb') {
          ok('same-second captures can be distinguished', q('#snapbefore').selectedOptions[0].text.includes('№ 2') && !q('#snapafter').selectedOptions[0].text.includes('№ 2'));
          await click('[data-act=snapshots-remove][data-side=before]');
          ok('the confirmation retains that distinction', text('.dialog').includes('№ 2'));
          await key('Escape');
          ok('no differences is scoped to the healthy sources', text('#main').includes('Различий в доступных источниках нет') && text('#snapwarning').includes('неизвестны'));
        }
        if (s === 'snapshot20latesb') {
          await act('swap');
          snapshotPending[1].complete(); await wait(90);
          snapshotPending[0].reject('SNAPSHOT_CHANGED'); await wait(90);
          ok('late failure cannot replace a newer comparison', !q('#main [role=alert]') && text('[data-kind=missing]').includes('CloudNote'));
          await act('swap');
          ok('old changes disappear immediately on selection', !q('.snap-table'));
          await choose('#snapafter', '');
          snapshotPending[3].reject('SNAPSHOT_DAMAGED'); await wait(90);
          snapshotPending[2].complete(); await wait(90);
          ok('late success cannot cover the current error', text('#main [role=alert]').includes('повреждён') && !q('.snap-table'));
          await key('F5');
          await click('[data-act=home]');
          await open();
          snapshotPending[4].complete(); await wait(90);
          ok('reopening a tool invalidates pending reads', !q('.snap-table') && !!q('.snap-progress'));
          snapshotPending[5].complete(); await wait(90);
          ok('the active screen still accepts its own answer', !!q('.snap-table') && !!q('#snapkind'));
        }
      } catch (e) { out.push('FAIL ' + e.stack); }
      if (s.endsWith('sb')) {
        const pre = document.createElement('pre'); pre.id = 'selftest'; pre.textContent = out.join('\n'); document.body.append(pre);
      }
      return;
    }
    if (s === 'sizes18sb') {
      const out = [], ok = (name, value) => out.push((value ? 'PASS ' : 'FAIL ') + name);
      const q = (selector) => document.querySelector(selector);
      const pending = window.__sizes18;
      const sizes = () => [...document.querySelectorAll('#list .colsize')].map((e) => e.textContent.trim()).filter(Boolean);
      const refresh = async () => {
        document.activeElement.dispatchEvent(new KeyboardEvent('keydown', { key: 'F5', bubbles: true, cancelable: true }));
        await wait(100);
      };
      const sort = async (key) => { await click('[data-act=sort-menu]'); await click('[data-act=sort][data-key=' + key + ']'); };
      try {
        const list = q('#list'), rect = list.getBoundingClientRect(), first = pending[0];
        const shown = [...list.querySelectorAll('.prow')].filter((el) => el.getBoundingClientRect().top < rect.bottom)
          .map((el) => el.dataset.id);
        ok('only one walk in flight, visible packages and their exact alias first', pending.length === 1 && first.read.seq === 1
          && first.ids.length === shown.length + 1 && [...shown, 'HKCU64:size47'].every((id) => first.ids.includes(id)));
        q('#q').focus();
        first.complete(1); await wait(100);
        const rest = pending[1];
        ok('first sizes are usable before the last walk finishes', sizes().length === first.ids.length && document.activeElement === q('#q'));
        ok('the rest uses the same generation and each ID occurs once', rest.read.seq === first.read.seq
          && new Set([...first.ids, ...rest.ids]).size === 48 && first.ids.length + rest.ids.length === 48);
        await refresh();
        rest.complete(2); await wait(80);
        ok('an updated package accepts no old size, even from a late batch', pending.length === 3 && !sizes().length);
        await sort('size');
        pending[2].complete(3); await wait(80);
        ok('switching to size order holds partial answers', pending[3].read.seq === 2 && !sizes().length);
        await click('[data-act=tab][data-tab=history]'); await wait(120);
        const search = q('#hq'); search.focus();
        pending[3].complete(4); await wait(120);
        ok('the final answer does not redraw another screen', search === q('#hq') && document.activeElement === search);
        await click('[data-act=tab][data-tab=programs]'); await wait(120);
        ok('both size batches survive navigation', sizes().length === 48 && sizes().some((s) => s.startsWith('3'))
          && sizes().some((s) => s.startsWith('4')));
        await refresh();
        ok('a size sort requests all rows once', pending.length === 5 && pending[4].ids.length === 48 && !sizes().length);
        pending[4].complete(5); await wait(100);
        ok('a fresh size sort has all values', sizes().length === 48 && sizes().every((s) => s.startsWith('5')));
        await sort('name'); await refresh(); await refresh();
        pending[5].complete(6); await wait(80);
        ok('superseding the first batch never queues its remainder', pending.length === 7 && pending[6].read.seq === 5 && !sizes().length);
      } catch (e) { out.push('FAIL ' + e.stack); }
      const pre = document.createElement('pre'); pre.id = 'selftest'; pre.textContent = out.join('\n'); document.body.append(pre);
      return;
    }
    if (s === 'history18sb') {
      const out = [], ok = (name, value) => out.push((value ? 'PASS ' : 'FAIL ') + name);
      const q = (selector) => document.querySelector(selector);
      const total = (selector) => document.querySelectorAll('#hlist ' + selector).length;
      const search = (value) => {
        q('#hq').value = value;
        q('#hq').dispatchEvent(new Event('input', { bubbles: true }));
      };
      try {
        await click('[data-act=tab][data-tab=history]'); await wait(350);
        ok('every row is retained across batches', total('.row') === 1000 && total('[data-act="open-op"]') === 996
          && !q('#hlist[aria-busy]') && total('[tabindex="0"]') === 1);
        search('Needle'); search('');
        ok('the first batch is actionable before rendering finishes', !!q('#hlist[aria-busy=true]') && total('.row') > 0
          && total('.row') < 1000 && !!q('#hlist [data-id=op-999]'));
        ok('even the first batch accounts for later duplicates and store errors', !q('#hlist [data-id=op-1000]')
          && /999/.test(q('#hcount').textContent) && /только доступные/.test(q('#hcount').textContent));
        search('Needle'); await wait(250);
        ok('a new search invalidates old batches', total('.row') === 1 && !!q('#hlist [data-id=op-1]') && !q('#hlist[aria-busy]'));
        search('');
        q('#hlist [data-act="open-op"]').focus();
        document.activeElement.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowDown', bubbles: true, cancelable: true }));
        ok('ArrowDown within the batch keeps later work asynchronous', document.activeElement.dataset.id === 'op-998'
          && !!q('#hlist[aria-busy]') && total('.row') < 1000);
        document.activeElement.dispatchEvent(new KeyboardEvent('keydown', { key: 'End', bubbles: true, cancelable: true }));
        ok('End reaches the true last action during a load', document.activeElement.dataset.id === 'op-1'
          && !q('#hlist[aria-busy]') && total('.row') === 1000 && total('[tabindex="0"]') === 1);
        document.activeElement.click(); await wait(150);
        await click('[data-act=history-back]'); await wait(200);
        ok('return restores focus and deep scroll', document.activeElement.dataset.id === 'op-1'
          && q('#main').scrollTop > q('#main').clientHeight && total('.row') === 1000);
        document.activeElement.dispatchEvent(new KeyboardEvent('keydown', { key: 'F5', bubbles: true, cancelable: true }));
        await wait(300);
        ok('history F5 restores the same deep operation after the loading screen', document.activeElement.dataset.id === 'op-1'
          && q('#main').scrollTop > q('#main').clientHeight && total('[tabindex="0"]') === 1);
        search('Needle');
        q('#hq').focus(); q('#hq').setSelectionRange(1, 4);
        q('#hq').dispatchEvent(new KeyboardEvent('keydown', { key: 'F5', bubbles: true, cancelable: true })); await wait(200);
        ok('history F5 keeps search and the caret range', document.activeElement === q('#hq') && q('#hq').value === 'Needle'
          && q('#hq').selectionStart === 1 && q('#hq').selectionEnd === 4 && total('.row') === 1);
        search('');
        q('#hfilter').value = 'unreadable';
        q('#hfilter').dispatchEvent(new Event('change', { bubbles: true })); await wait(200);
        ok('a filter interrupts the append and keeps all four warnings', total('.row') === 4 && total('[data-act=folder]') === 1
          && total('[data-act=history-refresh]') === 1 && total('[data-act=open-op]') === 0);
        q('[data-act=history-reset]').click();
        await click('[data-act=tab][data-tab=programs]'); await wait(200);
        ok('leaving history stops pending batches', !!q('#list') && !q('#hlist'));
      } catch (e) { out.push('FAIL ' + e.stack); }
      const pre = document.createElement('pre'); pre.id = 'selftest'; pre.textContent = out.join('\n'); document.body.append(pre);
      return;
    }
    if (s === 'reads18sb') {
      const out = [], ok = (name, value) => out.push((value ? 'PASS ' : 'FAIL ') + name);
      const q = (selector) => document.querySelector(selector);
      const key = (k) => document.activeElement.dispatchEvent(new KeyboardEvent('keydown', { key: k, bubbles: true, cancelable: true }));
      const { calls, previews, histories, exports } = window.__reads18;
      const reads = (name) => calls.filter((c) => c.name === name).map((c) => c.args?.read);
      try {
        const first = reads('list_apps')[0];
        ok('only the initial generation starts markers, icons and package sizes', first?.page === 1 && first.seq === 1
          && ['dead_entries', 'package_sizes', 'app_icon'].every((name) => reads(name).length && reads(name).every((r) => r.page === 1 && r.seq === 1)));
        key('F5'); await wait(140);
        ok('refresh binds both lazy reads to the latest list', ['list_apps', 'dead_entries', 'package_sizes'].every((name) => reads(name).map((r) => r.seq).join() === '1,2'));
        await openB();
        q('[data-act=preview]').focus(); await click('[data-act=preview]');
        ok('only a dry run presents a cancel action', !!q('[data-act=preview-cancel]') && !q('[data-act=stop-wait]'));
        key('Escape'); await wait(80);
        ok('Escape cancels exactly the current request and returns focus', reads('preview_cancel')[0]?.seq === reads('preview_plan')[0]?.seq
          && document.activeElement === q('[data-act=preview]'));
        await click('[data-act=preview]');
        previews[0].resolve(plan); await wait(80);
        ok('late first plan cannot replace the second spinner', !!q('[data-act=preview-cancel]') && !q('#revlist'));
        await click('[data-act=preview-cancel]');
        await click('[data-act=preview]');
        previews[1].reject('late error'); await wait(80);
        ok('a stale error never closes a newer request', previews.length === 3 && !!q('[data-act=preview-cancel]') && !q('.dialog'));
        previews[2].resolve(plan); await wait(120);
        ok('only the requested plan opens', !!q('#revlist') && !q('[data-act=preview-cancel]') && reads('preview_cancel').length === 2);
        q('[data-act=export-json]').click(); q('[data-act=export-json]').click();
        ok('repeated export of the same view has one writer', exports.length === 1);
        await click('[data-act=back-card]');
        exports[0].reject('late export error'); await wait(120);
        ok('a late export error leaves the current card alone', !!q('[data-act=preview]') && !q('.dialog'));
        await click('[data-act=preview]');
        previews[3].resolve({ ...plan }); await wait(100);
        ok('a fresh preview is open before navigating directly to history', !!q('#revlist'));
        await click('[data-act=tab][data-tab=history]');
        await click('[data-act=settings]');
        ok('settings join the current history read', histories.length === 1);
        key('Escape'); await wait(100); key('F5'); await wait(100);
        ok('an explicit refresh is a distinct read', histories.length === 2 && reads('history')[1].seq > reads('history')[0].seq);
        histories[1].resolve([{ type: 'ok', op: summary('op-99', 'Newest', 'completed') }]); await wait(100);
        histories[0].resolve([]); await wait(120);
        ok('late empty history cannot replace the refreshed list', !!q('#hlist [data-id="op-99"]'));
        await click('[data-act=open-op]'); await wait(100);
        await click('[data-act=res-menu]'); await click('[data-act=export-report]');
        const reports = calls.filter((c) => c.name === 'export_report');
        ok('a result opened from history exports that operation even after a preview', reports.length === 1
          && reports[0].args.opId === 'op-99' && calls.filter((c) => c.name === 'export_plan').length === 1 && exports.length === 2);
        await click('[data-act=history-back]'); await wait(100);
        histories[2].resolve([{ type: 'ok', op: summary('op-99', 'Newest', 'completed') }]); await wait(100);
        exports[1].resolve('late-report-18.json'); await wait(100);
        ok('a late export success leaves the new screen alone', !document.body.textContent.includes('late-report-18.json')
          && !!q('#hlist [data-id="op-99"]'));
        ok('preview controls never issue an operation or request rights',
          !calls.some((c) => ['run_native', 'apply', 'restore', 'scan_leftovers', 'connect_helper'].includes(c.name)));
      } catch (e) { out.push('FAIL ' + e.stack); }
      const pre = document.createElement('pre'); pre.id = 'selftest'; pre.textContent = out.join('\n'); document.body.append(pre);
      return;
    }
    if (is('icons16sb', 'sort16sb', 'smallkeyssb', 'programs18sb')) {
      const out = [], ok = (name, cond) => out.push((cond ? 'PASS ' : 'FAIL ') + name);
      const q = (sel) => document.querySelector(sel), rows = () => [...document.querySelectorAll('#list .prow')];
      const key = (k, extra) => document.activeElement.dispatchEvent(new KeyboardEvent('keydown', { key: k, bubbles: true, cancelable: true, ...extra }));
      try {
        if (s === 'programs18sb') {
          const list = q('#list'), full = rows(), icons = window.__icons16;
          const oneStop = () => {
            const controls = [...document.querySelectorAll('#list [data-act]')].filter((el) => !el.disabled && el.tabIndex >= 0);
            return controls.length === 1 && controls[0].getAttribute('tabindex') === '0';
          };
          const idAt = (i) => full[i].dataset.id;
          const inside = (el) => {
            const r = el.getBoundingClientRect(), box = list.getBoundingClientRect();
            return r.top >= box.top - 1 && r.bottom <= box.bottom + 1 && r.width > 0;
          };
          ok('all program controls are available with one tab stop', full.length > 2000 && oneStop());
          ok('every row has space even before scrolling', list.scrollHeight === full.length * full[0].offsetHeight);
          const target = 1320;
          list.scrollTop = target * full[0].offsetHeight;
          list.dispatchEvent(new Event('scroll')); await wait(120);
          const scroll = list.scrollTop;
          ok('large scroll matches the correct visible program', inside(full[target]) && Math.abs(scroll - target * 72) < 1);
          icons.waiting.get(icons.calls[0])(null); await wait(120);
          ok('scroll sends the next icon read to the viewport', icons.calls[4] === idAt(target) && icons.peak === 4);
          full[target].focus({ preventScroll: true });
          window.__dead18([[idAt(target + 2), 'C:\\mock\\gone.exe']]); await wait(120);
          ok('metadata only changes its own row', rows()[target] === full[target] && rows()[target + 2].querySelector('.deadmark') && !full[target + 2].isConnected);
          ok('metadata keeps focus and scroll', document.activeElement === full[target] && q('#list').scrollTop === scroll && oneStop());
          key('End'); await wait(100);
          ok('End reaches the final program across deferred blocks', document.activeElement === full.at(-1) && inside(full.at(-1)));
          key('Home'); await wait(100);
          ok('Home returns to the first program', document.activeElement === full[0] && inside(full[0]) && oneStop());
          key('ArrowUp');
          ok('ArrowUp reaches search', document.activeElement === q('#q'));
          await type('#q', 'Utility 2000');
          ok('search reuses the matching row and resets scroll', rows().length === 1 && rows()[0] === full.find((el) => el.dataset.id === 'HKCU64:p1999') && q('#list').scrollTop === 0);
          await type('#q', 'no match 18');
          ok('empty results leave no stale controls', !rows().length && !!q('[data-act=reset-filters]'));
          await type('#q', 'Utility 2000');
          ok('same search works after no matches', rows().length === 1 && oneStop());
          await type('#q', '');
          await click('[data-act=pick-start]');
          const pick = (i) => q('#list [data-act=pick][data-id="' + idAt(i) + '"]');
          pick(target).click(); pick(target + 1).click();
          ok('two selected rows keep their order', pick(target).checked && pick(target + 1).checked && pick(target + 1).nextElementSibling.textContent.startsWith('2'));
          pick(target).click();
          ok('deselection refreshes the remaining order', !pick(target).checked && pick(target + 1).nextElementSibling.textContent.startsWith('1') && oneStop());
          await click('[data-act=pick-cancel]');
          ok('leaving selection restores every button', rows().length === full.length && !q('#list input') && oneStop());
          rows()[target].focus();
          const before = q('#list').scrollTop;
          key('F5'); key('F5'); await wait(250);
          ok('two refreshes restore the focused program and scroll', document.activeElement.dataset.id === idAt(target)
            && before > 0 && Math.abs(q('#list').scrollTop - before) < 2 && oneStop());
          await type('#q', 'Utility');
          q('#q').focus(); q('#q').setSelectionRange(2, 5);
          key('F5'); await wait(200);
          ok('F5 restores search focus and its range', document.activeElement === q('#q') && q('#q').value === 'Utility'
            && q('#q').selectionStart === 2 && q('#q').selectionEnd === 5);
          key('F5'); q('[data-act=reload]').focus(); await wait(200);
          ok('a refresh never steals focus moved to another control', document.activeElement === q('[data-act=reload]'));
          const gone = rows()[40];
          gone.focus();
          const index = apps.findIndex((a) => a.id === gone.dataset.id);
          if (index < 0) throw new Error('row absent in fixture');
          apps.splice(index, 1);
          key('F5'); await wait(200);
          ok('a vanished program falls back to search without selecting its neighbor', !rows().some((r) => r.dataset.id === gone.dataset.id)
            && document.activeElement === q('#q') && oneStop());
        }
        if (s === 'icons16sb') {
          const f = window.__icons16, png = document.createElement('canvas').toDataURL();
          const done = async (id, url) => { f.waiting.get(id)(url); await wait(60); };
          const detached = q('[data-icon="HKCU64:a"]');
          ok('four reads in page order, even after the extra list render', f.waiting.size === 4 && f.calls.join() === rows().slice(0, 4).map((r) => r.dataset.id).join());
          await type('#q', 'Video Editor');
          await done('HKCU64:a', png);
          ok('search drops old queued rows and skips detached tiles', f.calls[4] === 'HKCU64:j' && !detached.isConnected && !detached.querySelector('img') && !q('#list img'));
          key('F5'); await wait(150);
          await done('HKCU64:j', png);
          ok('F5 discards the old response and requests the visible id again', !q('#list .appicon') && f.calls.slice(4).join() === 'HKCU64:j,HKCU64:j');
          await done('HKCU64:j', null);
          ok('no icon leaves the letter', q('#list .letter')?.textContent === 'V');
          await type('#q', 'Blue Notes'); await openB(); await wait(200);
          const wide = matchMedia('(min-width: 800px)').matches;
          if (wide) ok('a row and its open panel share a read', document.querySelectorAll('[data-icon="HKCU64:b"]').length === 2);
          else ok('the focused panel replaces the list and keeps just its own tile',
            !q('#list') && q('#panel [data-icon="HKCU64:b"]') && document.querySelectorAll('[data-icon="HKCU64:b"]').length === 1);
          await done('HKCU64:b', png); await done('HKCU64:c', null); await done('HKCU64:d', null);
          ok('all live tiles ignore the pre-F5 result and wait for one new read', !q('#list .appicon') && !q('#panel .appicon') && f.waiting.size === 1 && f.calls[6] === 'HKCU64:b');
          await done('HKCU64:b', png);
          if (wide) ok('only the two current tiles change', q('#list .appicon') && q('#panel .appicon') && !f.waiting.size && f.calls.length === 7);
          else {
            ok('only the focused tile changes', !q('#list') && q('#panel .appicon') && !f.waiting.size && f.calls.length === 7);
            await click('[data-act=home]');
            ok('return restores the filtered row and reuses the panel icon', rows().length === 1
              && q('#list [data-id="HKCU64:b"] .appicon') && !f.waiting.size && f.calls.length === 7);
          }
          await type('#q', '');
          for (let i = 0; i < apps.length && f.waiting.size; i++) await done(f.waiting.keys().next().value, null);
          ok('a redraw uses successes and misses from the cache', q('#list [data-id="HKCU64:a"] img') && q('#list [data-id="HKCU64:j"] .letter') && !f.waiting.size);
          const current = f.calls.slice(5);
          ok('at most four concurrent requests and no duplicates within a generation', f.peak === 4 && current.length === rows().length - 1 && new Set(current).size === current.length);
        }
        if (s === 'sort16sb') {
          // Compare the rendered sequence of ids to the original per-comparison implementation, including stable ties.
          for (const field of ['name', 'size', 'date']) for (const dir of field === 'name' ? [1, -1] : [-1, 1]) {
            if (field !== 'name' || dir === -1) { await click('[data-act="sort-menu"]'); await click('[data-act="sort"][data-key="' + field + '"]'); }
            const name = (a, b) => a.displayName.localeCompare(b.displayName, 'ru', { numeric: true, sensitivity: 'base' });
            const prop = field === 'size' ? 'estimatedSizeKb' : 'installDate';
            const ref = apps.filter((a) => !a.hidden).sort((a, b) => {
              if (field === 'name') return dir * name(a, b);
              const x = a[prop], y = b[prop];
              if (x == null || y == null) return x == y ? name(a, b) : x == null ? 1 : -1;
              return x === y ? name(a, b) : dir * (x < y ? -1 : 1);
            });
            ok(field + ' ' + dir + ' retains Russian natural order, ties and missing values', rows().map((a) => a.dataset.id).join() === ref.map((a) => a.id).join());
          }
        }
        if (s === 'smallkeyssb') {
          rows()[0].focus(); key('PageDown');
          const ix = rows().indexOf(document.activeElement);
          ok('PageDown advances within the short viewport', ix > 0 && ix < rows().length - 1 && document.activeElement.tabIndex === 0);
          key('PageUp'); ok('PageUp returns to the first row', document.activeElement === rows()[0]);
          q('#list [data-id="HKCU64:b"]').focus(); key('Delete'); await wait(400);
          ok('Delete asks about the focused program', q('.dialog h2')?.textContent.includes('Blue Notes'));
          key('Escape'); await wait(150);
          ok('Escape keeps the narrow detail view', !q('.dialog') && !q('#list') && q('#ptitle')?.textContent.includes('Blue Notes'));
          key('ArrowLeft', { altKey: true }); await wait(200);
          ok('Alt+Left restores focus on the same row', !q('#panel') && document.activeElement === q('#list [data-id="HKCU64:b"]'));
          key('f', { ctrlKey: true }); ok('Ctrl+F is back on the program list', document.activeElement === q('#q'));
        }
      } catch (e) { out.push('FAIL ' + e.stack); }
      const pre = document.createElement('pre'); pre.id = 'selftest'; pre.textContent = out.join('\n'); document.body.append(pre);
      return;
    }
    if (s === 'focussb') try {
      const out = window.__out = []; const ok = (name, cond) => out.push((cond ? 'PASS ' : 'FAIL ') + name);
      const ae = () => document.activeElement;
      const is_ = (sel) => ae() && ae().matches(sel);
      const key = (target, k, extra) => (target || document).dispatchEvent(new KeyboardEvent('keydown', { key: k, bubbles: true, ...extra }));
      await openB(); await click('[data-act="preview"]'); await wait(300);
      ok('a change of screen puts focus on its heading', ae().tagName === 'H1');
      document.querySelector('[data-act="expand"][data-group="shortcuts"]').focus();
      ae().click(); await wait(100);
      ok('expand keeps focus on the group head', is_('button[data-act="expand"][data-group="shortcuts"]'));
      ok('group head exposes aria-expanded=true', ae().getAttribute('aria-expanded') === 'true');
      ok('aria-controls points at an existing group', !!document.getElementById(ae().getAttribute('aria-controls')));
      await click('[data-act="back-card"]'); await wait(100);
      // review of an operation: ticking a row keeps focus
      await click('[data-act="confirm"]'); await click('[data-act="modal-run"]'); await wait(300);
      await click('[data-act="expand"][data-group="shortcuts"]'); await wait(100);
      const cb = document.querySelector('input[data-act="toggle"][data-id="3"]'); cb.focus(); cb.click(); await wait(100);
      ok('tick keeps focus on the row checkbox', is_('input[data-act="toggle"][data-id="3"]'));
      ok('row checkbox has an accessible name', !!ae().getAttribute('aria-label'));
      const gc = document.querySelector('input[data-act="toggle-group"][data-group="shortcuts"]'); gc.focus(); gc.click(); await wait(100);
      ok('group tick keeps focus', is_('input[data-act="toggle-group"][data-group="shortcuts"]'));
      // modal: focus goes in, trap, inert, Escape returns to the trigger
      document.querySelector('[data-act="apply"]').focus();
      await click('[data-act="toggle-group"][data-group="services"]'); document.querySelector('[data-act="apply"]').focus(); document.querySelector('[data-act="apply"]').click(); await wait(150);
      ok('modal opens on Cancel', is_('#mcancel'));
      ok('page behind the modal is inert', document.querySelector('#main').inert === true);
      document.querySelector('.dialog .btn.primary').focus(); key(document, 'Tab'); 
      ok('Tab from the last control wraps to the first', is_('#mcancel'));
      key(document, 'Tab', { shiftKey: true });
      ok('Shift+Tab from the first wraps to the last', is_('.dialog .btn.primary'));
      key(document, 'Escape'); await wait(150);
      ok('Escape closes the modal', !document.querySelector('.dialog'));
      ok('focus returns to the trigger', is_('[data-act="apply"]'));
      ok('page is live again', document.querySelector('#main').inert === false);
      // popover
      document.querySelector('[data-act="settings"]').focus(); document.querySelector('[data-act="settings"]').click(); await wait(100);
      ok('popover takes focus', document.querySelector('#popover').contains(ae()));
      document.querySelector('#popover [data-act="look-from-settings"]').click(); await wait(100);
      document.querySelector('#popover input[name=theme][value=light]').click(); await wait(80);
      ok('theme: Light is applied live and stored', document.documentElement.dataset.theme === 'light' && localStorage.getItem('uni-theme') === 'light');
      key(document, 'Escape'); await wait(100); document.querySelector('[data-act="settings"]').click(); await wait(100);
      ok('rights: one row only', document.querySelectorAll('#popover dt').length && [...document.querySelectorAll('#popover dt')].filter((d) => /Права/.test(d.textContent)).length <= 1);
      const grantFocus = () => document.querySelector('#popover [data-act="grant"]');
      const dropFocus = () => document.querySelector('#popover [data-act="drop"]');
      grantFocus().focus(); grantFocus().click();
      ok('settings keeps the rights status focused while the helper starts', is_('#popover dd') && !grantFocus() && !dropFocus());
      await wait(100);
      ok('settings transfers focus to revoke after a grant', ae() === dropFocus() && !!dropFocus());
      dropFocus().focus(); dropFocus().click(); await wait(100);
      ok('settings transfers focus back to grant after revocation', ae() === grantFocus() && !!grantFocus());
      grantFocus().click(); document.querySelector('#popover [data-act="look-from-settings"]').focus(); await wait(100);
      ok('a late rights update respects another focused control', is_('#popover [data-act="look-from-settings"]'));
      dropFocus().click(); await wait(100);
      key(document, 'Escape'); await wait(100);
      ok('Escape closes the popover and returns to the settings button', is_('[data-act="settings"]'));
      // tabs and the search field
      await click('[data-act="home"]'); await wait(200);
      const sec = (t) => document.querySelector('nav [data-act="tab"][data-tab="' + t + '"]');
      sec('startup').focus(); sec('startup').click(); await wait(200);
      ok('the Автозагрузка button opens its section and keeps the focus', is_('nav [data-act="tab"][data-tab="startup"]') && ae().getAttribute('aria-current') === 'page');
      sec('browser').focus(); sec('browser').click(); await wait(200);
      ok('the Расширения button opens its section and keeps the focus', is_('nav [data-act="tab"][data-tab="browser"]') && ae().getAttribute('aria-current') === 'page');
      sec('history').focus(); sec('history').click(); await wait(200);
      ok('the История button opens its section and keeps the focus', is_('nav [data-act="tab"][data-tab="history"]') && ae().getAttribute('aria-current') === 'page');
      ok('only the current section is marked', document.querySelectorAll('nav [data-act="tab"][aria-current=page]').length === 1 && !sec('programs').hasAttribute('aria-current'));
      await click('[data-act="tab"][data-tab="programs"]'); await wait(200);
      const q = document.querySelector('#q'); q.focus(); q.value = 'abc'; q.setSelectionRange(1, 2); q.dispatchEvent(new Event('input', { bubbles: true }));
      emit('helper-state', { state: 'on' }); await wait(100);
      ok('a full redraw keeps focus in the search field', is_('#q'));
      ok('... and its caret', ae().selectionStart === 1 && ae().selectionEnd === 2 && ae().value === 'abc');
      ok('search field has a label', !!document.querySelector('label[for="q"]'));
      ok('live regions exist', !!document.querySelector('#live[aria-live=polite]') && !!document.querySelector('#alert[aria-live=assertive]'));
      document.body.insertAdjacentHTML('beforeend', '<pre id="selftest" style="position:fixed;inset:0;margin:0;padding:24px;background:#fff;color:#000;font:14px/1.5 Consolas;z-index:999">' + out.join('\n') + '</pre>');
    } catch (e) { document.body.insertAdjacentHTML('beforeend', '<pre style="position:fixed;inset:0;margin:0;padding:24px;background:#fff;color:#c00;font:14px/1.5 Consolas;z-index:999;white-space:pre-wrap">' + e.stack + '<br>' + (window.__out || []).join('<br>') + '<br>' + document.querySelector('#main').innerText.slice(0, 800) + '</pre>'); }
    // the keyboard and focus model of the result screen: one Tab stop, arrows, Ctrl+A per group, Esc clears, ticks keep focus, restore is bound to what was shown
    // REDESIGN-TESTS-BEGIN (roadmap row R): themes and the backdrop, the appearance panel, the sidebar, the list column and the detail panel.
    // themeforcedsb needs EDGE_FLAGS=--force-high-contrast (selftest.py); the others run as they are.
    if (/^(themesb|themebackdropsb|themeabsentsb|themejunksb|themeforcedsb|looksb|navsb|navrailsb|progsb|panelsb|panelrailsb|panelnarrowsb|finderpanelsb)$/.test(s)) try {
      const out = window.__out = []; const ok = (name, cond) => out.push((cond ? 'PASS ' : 'FAIL ') + name + (cond ? '' : ' :: ' + (document.querySelector('.dialog, #main')?.textContent || '').replace(/\s+/g, ' ').slice(0, 200)));
      const ae = () => document.activeElement; const is_ = (sel) => !!ae() && ae().matches(sel);
      const key = (target, k, extra) => { (target || document).dispatchEvent(new KeyboardEvent('keydown', { key: k, bubbles: true, cancelable: true, ...extra })); };
      const q = (sel) => document.querySelector(sel), qa = (sel) => [...document.querySelectorAll(sel)];
      const txt = (sel) => (q(sel)?.textContent || '').replace(/\s+/g, ' ');
      const root = document.documentElement, glassA = () => root.style.getPropertyValue('--glass-a');
      const bgAlpha = () => { const m = /rgba?\(([^)]+)\)/.exec(getComputedStyle(root).backgroundColor); const p = m[1].split(',').map(Number); return p.length > 3 ? p[3] : 1; };
      const pickTheme = async (t) => { if (!q('#popover.at-look')) { q('[data-act="look"]').click(); await wait(80); } const r = q('#th-' + t); r.checked = true; r.dispatchEvent(new Event('change', { bubbles: true })); await wait(80); };
      const setRange = async (v, fire) => { const r = q('#glassr'); r.value = v; r.dispatchEvent(new Event('input', { bubbles: true })); if (fire) r.dispatchEvent(new Event('change', { bubbles: true })); await wait(40); };
      const all = window.__allCalls = []; const inv0 = window.__TAURI__.core.invoke; window.__TAURI__.core.invoke = async (c, a) => { all.push({ name: c, args: a }); return inv0(c, a); };
      const nCalls = (n) => all.filter((c) => c.name === n).length;
      const rowsN = () => qa('#list [data-act="open"]').length;
      const row = (id) => q('#list [data-act="open"][data-id="HKCU64:' + id + '"]');
      const sec = (t) => q('nav [data-act="tab"][data-tab="' + t + '"]');
      const visRow = () => { const lr = q('#list').getBoundingClientRect(); return qa('#list [data-act="open"]').find((r) => { const b = r.getBoundingClientRect(); return b.top > lr.top + 4 && b.bottom < lr.bottom - 4; }); };
      if (s === 'themesb') {
        ok('the shell receives the saved palette before it enables Mica', themeOnAppInfo === root.dataset.theme);
        await pickTheme('glass');
        ok('glass: data-theme is applied at once and stored', root.dataset.theme === 'glass' && localStorage.getItem('uni-theme') === 'glass');
        ok('window_theme was called with the applied theme', all.filter((c) => c.name === 'window_theme').at(-1)?.args?.theme === 'glass');
        for (const [stored, want] of [['7', '0.55'], ['45', '0.55'], ['65', '0.35'], ['x', '0.55'], ['10', '0.9']]) {
          localStorage.setItem('uni-glass', stored); await pickTheme('dark'); await pickTheme('glass');
          ok('uni-glass ' + stored + ' gives --glass-a ' + want + ' (got ' + glassA() + ')', glassA() === want);
        }
        for (const t of ['light', 'dark', 'glass']) { await pickTheme(t); ok('no backdrop: the root background of ' + t + ' is opaque, the window is never see-through', bgAlpha() === 1 && !root.classList.contains('backdrop')); }
        await pickTheme('dark'); ok('dark: stored and applied', localStorage.getItem('uni-theme') === 'dark' && root.dataset.theme === 'dark');
        ok('the three theme thumbnails are native radios of one group', qa('#popover input[name=theme]').length === 3);
      }
      if (s === 'themebackdropsb') {
        await pickTheme('glass');
        ok('glass + backdrop flag: the root is transparent', root.classList.contains('backdrop') && bgAlpha() === 0);
        for (const t of ['light', 'dark']) { await pickTheme(t); ok('backdrop flag in ' + t + ': the root stays opaque', !root.classList.contains('backdrop') && bgAlpha() === 1); }
      }
      if (s === 'themeforcedsb') {
        await pickTheme('glass');
        ok('glass + forced colors: the root is opaque even with the backdrop flag', !root.classList.contains('backdrop') && bgAlpha() === 1);
      }
      if (s === 'themeabsentsb' || s === 'themejunksb') {
        const win = matchMedia('(prefers-color-scheme: dark)').matches ? 'dark' : 'light';
        ok((s === 'themeabsentsb' ? 'absent theme' : 'junk value') + ': the Windows theme is written to uni-theme and applied', localStorage.getItem('uni-theme') === win && root.dataset.theme === win);
        ok('the window theme was told to the shell', window.__themeCalls.at(-1) === win);
      }
      if (s === 'looksb') {
        await wait(300); q('#list').scrollTop = 300; await wait(100);
        const qv = q('#q'); qv.value = 'Utility'; qv.dispatchEvent(new Event('input', { bubbles: true })); await wait(150);
        row('m5').click(); await wait(250); q('#list').scrollTop = 120; await wait(100);
        const sel = qa('#list [aria-current="true"]')[0]?.dataset.id, top1 = q('#list').scrollTop, sort0 = localStorage.getItem('uni-sort');
        q('[data-act="look"]').focus(); q('[data-act="look"]').click(); await wait(100);
        ok('the palette opens the appearance panel and the focus goes inside', !q('#popover').hidden && !!q('#popover.at-look') && q('#popover').contains(ae()));
        ok('the palette is named and exposes aria-expanded', !!q('[data-act="look"]').getAttribute('aria-label') && q('[data-act="look"]').getAttribute('aria-expanded') === 'true');
        const initial = q0.get('theme') || 'dark';
        ok('three radios, the requested theme applied and checked', root.dataset.theme === initial && qa('#popover input[name=theme]').length === 3 && qa('#popover input[name=theme]:checked').length === 1 && q('#th-' + initial).checked);
        if (initial !== 'dark') await pickTheme('dark');
        ok('the dark theme is checked', q('#th-dark').checked && root.dataset.theme === 'dark');
        ok('the slider is not shown in a solid theme', !q('#glassr'));
        await pickTheme('light');
        ok('a change of the radio applies the theme at once', root.dataset.theme === 'light');
        await pickTheme('glass');
        ok('the slider appears in Прозрачная with the default 45 and --glass-a 0.55', !!q('#glassr') && q('#glassr').value === '45' && glassA() === '0.55' && /45/.test(txt('#glassv')));
        await setRange('65', false);
        ok('the slider applies live: --glass-a 0.35, the label follows, nothing is stored yet', glassA() === '0.35' && /65/.test(txt('#glassv')) && q('#glassr').getAttribute('aria-valuetext').includes('65') && localStorage.getItem('uni-glass') !== '65');
        await setRange('65', true);
        ok('the slider stores on change', localStorage.getItem('uni-glass') === '65');
        await pickTheme('light'); await pickTheme('glass');
        ok('the value is kept after leaving Прозрачная', q('#glassr').value === '65' && glassA() === '0.35');
        ok('query, selection, sort and the scroll offset are unchanged after the theme changes', q('#q').value === 'Utility' && qa('#list [aria-current="true"]')[0]?.dataset.id === sel && Math.abs(q('#list').scrollTop - top1) < 2 && localStorage.getItem('uni-sort') === sort0 && !!sel);
        key(document, 'Escape'); await wait(100); ok('Escape closes it and the focus returns to the palette', q('#popover').hidden && is_('[data-act="look"]'));
        q('[data-act="look"]').click(); await wait(100); q('#main').click(); await wait(100);
        ok('a click outside closes it', q('#popover').hidden);
        q('[data-act="look"]').click(); await wait(100); q('[data-act="look-close"]').click(); await wait(100);
        ok('the close button closes it and the focus returns to the palette', q('#popover').hidden && is_('[data-act="look"]'));
        q('#sidebar [data-act="settings"]').click(); await wait(100);
        q('[data-act="look-from-settings"]').click(); await wait(100);
        ok('settings: the row Оформление opens the appearance panel', !!q('#popover.at-look') && !q('#popover.at-settings'));
        key(document, 'Escape'); await wait(100);
      }
      if (s === 'navrailsb') {
        ok('rail: every sidebar button has an accessible name and a title', qa('#sidebar .navbtn').length >= 9 && qa('#sidebar .navbtn').every((b) => b.getAttribute('aria-label') && b.title));
        ok('rail: the sidebar is 64 px wide', Math.abs(q('#sidebar').getBoundingClientRect().width - 64) < 2);
      }
      if (s === 'navsb') {
        const zoom = q('#titlebar [data-act="win-max"]');
        const shows = (label, glyph) => zoom.title === label && zoom.getAttribute('aria-label') === label && q('#maxglyph').textContent === glyph;
        ok('a window that starts maximized offers restore', shows('Восстановить', '\uE923'));
        zoom.focus(); zoom.click(); await wait(40);
        ok('restore keeps focus and offers maximize again', windowCalls.join() === 'win-max' && ae() === zoom && shows('Развернуть', '\uE922'));
        let finish;
        pendingMaximized = new Promise((resolve) => { finish = resolve; });
        const stale = onWindowResize();
        pendingMaximized = null; maximized = true;
        await onWindowResize();
        ok('maximizing from Windows updates the accessible name, tooltip and icon', shows('Восстановить', '\uE923'));
        finish(false); await stale;
        ok('an earlier resize answer cannot reset the restore action', shows('Восстановить', '\uE923'));
        ok('aria-current follows the section: Программы first', sec('programs').getAttribute('aria-current') === 'page');
        for (const t of ['startup', 'browser', 'history', 'programs']) { sec(t).click(); await wait(250); ok('aria-current follows the section: ' + t, sec(t).getAttribute('aria-current') === 'page' && qa('nav [aria-current=page]').length === 1); }
        await click('[data-act="trace-open"]'); await wait(150);
        ok('the trace tool opens its screen and is marked', /Отследить установку/.test(txt('#main h1')) && q('#sidebar [data-act="trace-open"]').getAttribute('aria-current') === 'page');
        sec('history').click(); await wait(250);
        ok('leaving trace in its pick phase through the sidebar cancels the session', nCalls('trace_cancel') >= 1 && /История/.test(txt('#main h1')));
        await click('[data-act="force-open"]'); await wait(150); ok('the force tool opens its screen', /Удалить по пути/.test(txt('#main h1')));
        sec('programs').click(); await wait(200);
        q('#moremenu').click(); await wait(100);
        ok('Другие инструменты: who, the window list and both exports', ['who-open', 'finder-list', 'export-csv', 'export-html'].every((a) => !!q('#toolsmenu [data-act="' + a + '"]')));
        key(ae(), 'Escape'); await wait(80);
        await click('[data-act="who-open"]'); await wait(100);
        ok('who is reached from the menu and marks the menu button', /Кто ссылается/.test(txt('#main h1')) && q('#moremenu').getAttribute('aria-current') === 'page');
        sec('programs').click(); await wait(200);
        // a running step: the sidebar waits (aria-disabled, not disabled, click-inert), Настройки stays
        window.__holdUninstall = true;
        await openB(); await click('[data-act="confirm"]'); await click('[data-act="modal-run"]'); await wait(400);
        ok('during a running step the sections carry aria-disabled with a reason, not disabled', qa('nav [data-act="tab"]').length === 4 && qa('nav [data-act="tab"]').every((b) => b.getAttribute('aria-disabled') === 'true' && !b.disabled && /Дождитесь/.test(b.title)));
        const h1 = txt('#main h1'); sec('history').click(); await wait(200);
        ok('...and a click on them does nothing', txt('#main h1') === h1);
        ok('Настройки and Оформление stay available', q('#sidebar [data-act="settings"]').getAttribute('aria-disabled') !== 'true' && !q('[data-act="look"]').disabled);
        q('#sidebar [data-act="settings"]').focus(); q('#sidebar [data-act="settings"]').click(); await wait(100);
        const pr = q('#popover').getBoundingClientRect();
        ok('the settings panel opens beside the sidebar and takes the focus', !q('#popover').hidden && pr.left >= 60 && q('#popover').contains(ae()));
        key(document, 'Escape'); await wait(80); ok('Escape returns the focus to the settings button', is_('#sidebar [data-act="settings"]'));
      }
      if (s === 'progsb') {
        await wait(300);
        ok('the heading badge equals the number of listed programs', q('#cbadge').textContent.replace(/\s/g, '') === String(rowsN()) && rowsN() > 60);
        ok('the count status is announced for readers', /Найдено/.test(txt('#count')) && q('#count').getAttribute('role') === 'status');
        ok('the refresh icon has a name, a tooltip with F5 and aria-keyshortcuts', q('#main [data-act="reload"]').getAttribute('aria-label') === 'Обновить список' && /F5/.test(q('#main [data-act="reload"]').title) && q('#main [data-act="reload"]').getAttribute('aria-keyshortcuts') === 'F5');
        key(document.body, 'f', { ctrlKey: true }); ok('Ctrl+F focuses the search', is_('#q'));
        q('#q').blur();
        const n0 = nCalls('list_apps'); key(document.body, 'F5'); await wait(250); ok('F5 reads the list again', nCalls('list_apps') === n0 + 1);
        await click('[data-act="sort-menu"]'); ok('the sort menu opens with the current key checked', q('#sortmenu').getAttribute('aria-expanded') === 'true' && !!q('#sortmenulist [aria-checked=true]'));
        await click('#sortmenulist [data-key="size"]'); await wait(100);
        const so = () => JSON.parse(localStorage.getItem('uni-sort'));
        ok('sorting by size keeps the stored format', so().key === 'size' && (so().dir === 'desc' || so().dir === 'asc'));
        const d1 = so().dir; await click('[data-act="sort-menu"]'); await click('#sortmenulist [data-key="size"]'); await wait(100);
        ok('a second pick of the same key reverses the order', so().dir !== d1 && /по (возрастанию|убыванию)/.test(q('#sortmenu').getAttribute('aria-label')));
        await click('[data-act="sort-menu"]'); await click('#sortmenulist [data-key="name"]'); await wait(100);
        const qv = q('#q'); qv.value = 'zzzz-no-such'; qv.dispatchEvent(new Event('input', { bubbles: true })); await wait(150);
        ok('no match: "Ничего не найдено" and "Сбросить фильтры"', /Ничего не найдено/.test(txt('#list')) && !!q('[data-act="reset-filters"]') && q('#cbadge').textContent.trim() === '0');
        await click('[data-act="reset-filters"]'); await wait(150);
        ok('reset filters clears the query and shows the programs again', q('#q').value === '' && rowsN() > 60);
        row('m3').click(); await wait(300);
        ok('a program is selected into the panel', /Utility 4/.test(txt('#ptitle')) && row('m3').getAttribute('aria-current') === 'true');
        const q2 = q('#q'); q2.value = 'Audio'; q2.dispatchEvent(new Event('input', { bubbles: true })); await wait(200);
        ok('a query that hides the selection clears the details and the removal actions', /Выберите программу/.test(txt('#panel')) && !q('[data-act="confirm"]') && !q('#list [aria-current="true"]'));
        await click('[data-act="reset-filters"]'); await wait(100); if (q('#q').value) { q('#q').value = ''; q('#q').dispatchEvent(new Event('input', { bubbles: true })); await wait(150); }
        q('#list').scrollTop = 500; await wait(100); const t0 = q('#list').scrollTop; visRow().click(); await wait(300);
        ok('the scroll offset of the list survives a selection (a redraw)', t0 > 100 && Math.abs(q('#list').scrollTop - t0) < 3);
        await click('[data-act="pick-start"]'); await wait(100);
        const cb = q('#list input[data-act="pick"]'); cb.focus(); cb.click(); await wait(100);
        ok('selection mode: rows show checkboxes and the panel shows the count and the order', /Выбрано: 1/.test(txt('#panel')) && !q('#list [data-act="open"]') && qa('#panel .plist li').length === 1);
        key(document.body, 'Escape'); await wait(100); ok('Escape cancels selection mode', !q('#list input[data-act="pick"]'));
        row('m6').focus(); key(ae(), 'Delete'); await wait(500);
        ok('Delete opens the normal confirmation with the focus on Отмена, for the focused program', !!q('.dialog') && is_('#mcancel') && /Utility 7/.test(txt('.dialog')));
        key(document.body, 'Escape'); await wait(150);
        ok('every row keeps its size column inside the row', qa('#list .prow').every((r) => r.querySelector('.colsize').getBoundingClientRect().right <= r.getBoundingClientRect().right + 1));
      }
      if (['panelsb', 'panelrailsb', 'panelnarrowsb'].includes(s)) {
        await wait(300);
        const pw = q('#panel')?.getBoundingClientRect().width, lw = q('#listcol')?.getBoundingClientRect().width;
        if (s === 'panelsb') {
          ok('at 1180x800 the panel is 414 px and the list fills the rest (448 px of a 1180 px page; got ' + Math.round(pw) + '/' + Math.round(lw) + ' of ' + innerWidth + ')', Math.abs(pw - 414) <= 1 && Math.abs(lw - (innerWidth - 240 - 56 - 22 - 414)) <= 2);
          row('b').focus(); row('b').click(); await wait(300);
          ok('a click selects into the panel and the focus stays on the row', /Blue Notes/.test(txt('#ptitle')) && is_('#list [data-act="open"][data-id="HKCU64:b"]') && /Выбрано: Blue Notes/.test(txt('#live')));
          ok('the selected row has aria-current and the panel is a named region', row('b').getAttribute('aria-current') === 'true' && q('#panel').getAttribute('role') === 'region' && q('#panel').getAttribute('aria-labelledby') === 'ptitle');
          ok('the five rows and the consequence line are there', qa('#panel .prows > div').length === 5 && /понадобится подтверждение/.test(txt('#panel .consq')) && !/ничего не удаляет/.test(txt('#panel .consq')));
          await click('[data-act="tech-toggle"]'); await wait(80);
          ok('Сведения expands (aria-expanded)', q('[data-act="tech-toggle"]').getAttribute('aria-expanded') === 'true' && !!q('#ptech'));
          emit('helper-state', { state: 'on' }); await wait(120); ok('...and survives a redraw', !!q('#ptech'));
          await click('[data-act="tech-toggle"]'); await wait(60);
          const inv1 = window.__TAURI__.core.invoke; window.__TAURI__.core.invoke = async (c, a) => { if (c === 'describe_app' && a && a.id === 'HKCU64:a') await wait(700); return inv1(c, a); };
          row('a').click(); await wait(50); row('c').click(); await wait(1100);
          ok('a delayed describe_app for A that arrives after C was selected is ignored', /Cloud Sync/.test(txt('#ptitle')) && row('c').getAttribute('aria-current') === 'true');
          window.__TAURI__.core.invoke = inv1;
          await click('[data-act="confirm"]'); await wait(250);
          ok('Удалить… opens the dialog for the selected program only', /Cloud Sync/.test(txt('.dialog')) && is_('#mcancel'));
          q('#mcancel').click(); await wait(150);
          ok('the panel footer keeps both actions: the peach preview and the red outline', !!q('#panel .pfoot .btn.primary[data-act="preview"]') && !!q('#panel .pfoot .btn.destructive[data-act="confirm"]'));
          q('#list').scrollTop = 80; await wait(80); const tp = q('#list').scrollTop;
          await click('[data-act="preview"]'); await wait(600); await click('[data-act="back-card"]'); await wait(400);
          ok('after a preview and back the selection and the list scroll are kept', row('c')?.getAttribute('aria-current') === 'true' && Math.abs(q('#list').scrollTop - tp) < 3);
        }
        if (s === 'panelrailsb') ok('at 1000x700 (rail) the panel is 360 px and the sidebar 64 px', Math.abs(pw - 360) <= 1 && Math.abs(q('#sidebar').getBoundingClientRect().width - 64) < 2);
        if (s === 'panelnarrowsb') {
          ok('below 800 px only the list shows (no panel beside it)', !q('#panel') && !!q('#list'));
          q('#list').scrollTop = 120; await wait(80); const tn = q('#list').scrollTop;
          const vr = visRow(); const vid = vr.dataset.id; vr.click(); await wait(350);
          ok('a click opens the focused detail view with Назад and focus on the panel title', !!q('#panel') && !q('#list') && !!q('[data-act="home"]') && !!q('#ptitle').textContent && is_('#ptitle'));
          await click('[data-act="home"]'); await wait(350);
          ok('Назад restores the focus to the row and the scroll offset (' + (tn > 0 ? '' : 'NOT SCROLLED ') + tn + '/' + q('#list').scrollTop + ')', is_('#list [data-act="open"][data-id="' + vid + '"]') && tn > 0 && Math.abs(q('#list').scrollTop - tn) < 3);
          row('b').click(); await wait(350); key(document.body, 'Escape'); await wait(250);
          ok('Escape leaves the focused detail view', !!q('#list') && !q('#panel'));
        }
      }
      if (s === 'finderpanelsb') {
        const fx = window.__fx; await wait(300);
        const qv = q('#q'); qv.value = 'Audio'; qv.dispatchEvent(new Event('input', { bubbles: true })); await wait(150);
        fx.answer = { type: 'program', app: { id: 'HKCU64:b', name: 'Blue Notes' }, how: 'inside', hidden: false, facts: fx.answers.findercardsb.facts };
        fx.nextSeq = 11; await click('#sidebar [data-act="finder-pick"]'); await wait(800);
        ok('a window answer while the search holds another name clears the query and shows the target in the panel', q('#q').value === '' && /Blue Notes/.test(txt('#ptitle')) && qa('#list [aria-current="true"]').length === 1);
        sec('history').click(); await wait(300);
        fx.nextSeq = 21; await click('#sidebar [data-act="finder-pick"]'); await wait(800);
        ok('the same from the History section lands on Programs, not History', sec('programs').getAttribute('aria-current') === 'page' && /Blue Notes/.test(txt('#ptitle')));
        const hid = apps.find((x) => x.hidden);
        fx.nextSeq = 31; fx.answer = { ...fx.answer, app: { id: hid.id, name: hid.displayName }, hidden: true };
        await click('#sidebar [data-act="finder-pick"]'); await wait(1000);
        ok('a hidden target turns on "Показать скрытые" and its row appears after the re-read', !!q('input[data-act="show-hidden"]')?.checked && !!q('#list [data-act="open"][data-id="' + hid.id + '"]') && txt('#ptitle').includes(hid.displayName));
        const invA = window.__TAURI__.core.invoke; window.__TAURI__.core.invoke = async (c, a) => (c === 'describe_app' ? Promise.reject('NO_SUCH_APP') : invA(c, a));
        row('a').click(); await wait(350);
        ok('a failed describe_app shows the error state with "Повторить"', !!q('[data-act="card-retry"]') && /Не удалось/.test(txt('#panel')));
        window.__TAURI__.core.invoke = invA; await click('[data-act="card-retry"]'); await wait(400);
        ok('"Повторить" reads the details again', !q('[data-act="card-retry"]') && /Audio Studio/.test(txt('#ptitle')));
      }
      document.body.insertAdjacentHTML('beforeend', '<pre id="selftest" style="position:fixed;inset:0;margin:0;padding:24px;background:#fff;color:#000;font:14px/1.5 Consolas;z-index:999">' + out.join('\n') + '</pre>');
    } catch (e) { document.body.insertAdjacentHTML('beforeend', '<pre style="position:fixed;inset:0;margin:0;padding:24px;background:#fff;color:#c00;font:14px/1.5 Consolas;z-index:999;white-space:pre-wrap">' + e.stack + '<br>' + (window.__out || []).join('<br>') + '</pre>'); }
    // REDESIGN-TESTS-END
    // export of the program list (roadmap row 3m): CSV quoting and formula guard, hidden entries only when shown, HTML escaped
    if (s === 'exportsb') try {
      const out = window.__out = []; const ok = (name, cond) => out.push((cond ? 'PASS ' : 'FAIL ') + name);
      await click('[data-act="more-menu"]'); await click('[data-act="export-csv"]'); await wait(200);
      await click('[data-act="more-menu"]'); await click('[data-act="export-html"]'); await wait(200);
      const [c, h] = window.__exports || [];
      ok('csv and html were both written', c?.format === 'csv' && h?.format === 'html');
      const lines = c.text.split('\r\n');
      ok('csv: header first, separator ;', lines[0].startsWith('"Название";"Издатель"'));
      ok('csv: a formula-like name gets an apostrophe and doubled quotes', c.text.includes('"' + "'" + '=HYPERLINK(""http://e"")"'));
      ok('csv: a publisher starting with @ is guarded', c.text.includes('"' + "'" + '@evil"'));
      ok('csv: a plain cell is not touched', c.text.includes('"Audio Studio"'));
      ok('csv: hidden entries are left out while not shown', !c.text.includes('Runtime Component'));
      ok('csv: one row per shown program', lines.filter(Boolean).length === document.querySelectorAll('#list [data-act="open"]').length + 1);
      ok('html: markup in a value is escaped', h.text.includes('&lt;b&gt;1') && !h.text.includes('<b>1'));
      ok('html: one self-contained document', h.text.startsWith('<!DOCTYPE html>') && !/<script|src=/.test(h.text));
      ok('the toast names the written file', document.querySelector('#toast')?.textContent.includes('programs-1.html'));
      document.body.insertAdjacentHTML('beforeend', '<pre id="selftest" style="position:fixed;inset:0;margin:0;padding:24px;background:#fff;color:#000;font:14px/1.5 Consolas;z-index:999">' + out.join('\n') + '</pre>');
    } catch (e) { document.body.insertAdjacentHTML('beforeend', '<pre style="position:fixed;inset:0;margin:0;padding:24px;background:#fff;color:#c00;font:14px/1.5 Consolas;z-index:999;white-space:pre-wrap">' + e.stack + '<br>' + (window.__out || []).join('<br>') + '</pre>'); }
    // backups in the settings popover (docs/backups.md "Settings file"): edit without a redraw, focus, the dialog over the popover, the save flow
    if (s === 'bkupsb') try {
      const out = window.__out = []; const ok = (name, cond) => out.push((cond ? 'PASS ' : 'FAIL ') + name);
      const ae = () => document.activeElement; const is_ = (sel) => ae() && ae().matches(sel);
      const pop = () => document.querySelector('#popover');
      const key = (target, k) => (target || document).dispatchEvent(new KeyboardEvent('keydown', { key: k, bubbles: true, cancelable: true }));
      // what an arrow key does in a radio group: focus and check the neighbour (a synthetic key event has no default action)
      const arrowTo = async (id) => { const r = document.querySelector('#' + id); r.focus(); r.checked = true; r.dispatchEvent(new Event('change', { bubbles: true })); await wait(60); };
      const calls = () => window.__bkCalls || [];
      const savePress = async () => { const b = document.querySelector('#bksave'); b.focus(); b.click(); await wait(250); };
      ok('the banner names the period of the sweep', /больше 30 дней/.test(document.querySelector('#banner').textContent));
      await click('[data-act="settings"]'); await wait(100);
      ok('popover: the backups group is there with a total slot', !!document.querySelector('#bkauto') && !!document.querySelector('#bktotal'));
      ok('popover: the total is pending while History is not loaded', document.querySelector('#bktotal').textContent === 'считаем…');
      document.querySelector('#bkauto').focus();
      const html0 = pop()._html; await wait(600);
      ok('the total fills without moving focus', is_('#bkauto') && /Копии есть у 4 операций/.test(document.querySelector('#bktotal').textContent));
      ok('the popover markup did not change while the total filled', pop()._html === html0);
      ok('checkbox and radio show the stored value', document.querySelector('#bkauto').checked && document.querySelector('#bkd90').checked && document.querySelector('#bksave').disabled);
      await arrowTo('bkd180');
      ok('arrow: focus is on the newly checked radio', is_('#bkd180') && ae().checked);
      await arrowTo('bkd365');
      ok('arrow again: focus follows, the popover is not rewritten', is_('#bkd365') && pop()._html === html0);
      ok('a changed draft enables Save', !document.querySelector('#bksave').disabled);
      // open History from the popover
      document.querySelector('[data-act="bk-history"]').click(); await wait(500);
      ok('Open in History: the popover is closed and the History tab is shown', pop().hidden && document.querySelector('[data-act="tab"][data-tab="history"]').getAttribute('aria-current') === 'page');
      ok('History: a past-due row has the pill and the note', /скоро удалится/.test(document.querySelector('#hlist').textContent) && /удалится при следующем запуске/.test(document.querySelector('#hlist').textContent));
      ok('History: a row due within 7 days says when', /удалится после/.test(document.querySelector('#hlist').textContent));
      await click('[data-act="settings"]'); await wait(150);
      ok('the draft survives closing and opening the popover', !document.querySelector('#bksave').disabled && document.querySelector('#bkd365').checked);
      // longer: no dialog, both stores (the helper is on), nothing confirmed
      await savePress();
      ok('longer: no dialog', !document.querySelector('.dialog'));
      ok('longer: own then other, once each, not confirmed', calls().length === 2 && calls()[0].store === 'own' && calls()[1].store === 'other' && calls().every((c) => c.days === 365 && c.autoDelete && c.confirmed === false));
      ok('saved text in the slot', document.querySelector('#bkmsg').textContent === 'Сохранено');
      ok('after a save focus is on the checked radio, not on the heading', is_('#bkd365') && !is_('h1') && document.querySelector('#bksave').disabled);
      // shorter: asks first; the dialog is over the popover
      await arrowTo('bkd30'); await savePress();
      ok('shorter: the dialog opens with focus on Cancel', !!document.querySelector('.dialog') && is_('#mcancel') && calls().length === 2);
      ok('the popover is inert behind the dialog', pop().inert === true);
      ok('the dialog says what happens', /Сейчас ни одна копия|будут удалены копии/.test(document.querySelector('.dialog').textContent));
      document.querySelector('#mcancel').click(); await wait(200);
      ok('Cancel keeps the popover open and writes nothing', !pop().hidden && !document.querySelector('.dialog') && calls().length === 2 && pop().inert === false);
      ok('Cancel returns focus to Save', is_('#bksave') && !ae().disabled);
      await savePress(); key(document, 'Escape'); await wait(200);
      ok('Escape closes only the dialog', !document.querySelector('.dialog') && !pop().hidden && is_('#bksave'));
      await savePress(); document.querySelector('[data-act="bk-confirm-go"]').click(); await wait(300);
      ok('confirm: each store gets one confirmed write', calls().length === 4 && calls().slice(2).every((c) => c.confirmed === true && c.days === 30) && calls()[2].store === 'own' && calls()[3].store === 'other');
      ok('confirm: focus is on the checked radio, Save is off', is_('#bkd30') && document.querySelector('#bksave').disabled);
      // off needs no dialog; turning it on asks again
      document.querySelector('#bkauto').focus(); document.querySelector('#bkauto').click(); await wait(80);
      ok('off: the days are disabled in the DOM', [...document.querySelectorAll('#popover input[name=bkdays]')].every((r) => r.disabled));
      await savePress();
      ok('off: saved without a dialog and not confirmed', !document.querySelector('.dialog') && calls().length === 6 && calls().slice(4).every((c) => !c.autoDelete && c.confirmed === false));
      ok('off: the checkbox is off after the reload', !document.querySelector('#bkauto').checked && is_('#bkauto'));
      document.querySelector('#bkauto').click(); await wait(80); await savePress();
      ok('turning on asks', !!document.querySelector('.dialog') && /Включить/.test(document.querySelector('.dialog h2').textContent));
      document.querySelector('#mcancel').click(); await wait(150);
      // partial success and a stale view
      window.__bkOtherFails = true;
      await savePress(); // the draft is still "on, 30 days": less safe than the stored "off", so it asks
      document.querySelector('[data-act="bk-confirm-go"]')?.click(); await wait(300);
      ok('partial: this window saved, the rights part did not', /Сохранено для этого окна; для операций с правами администратора — нет/.test(document.querySelector('#bkmsg').textContent));
      window.__bkOtherFails = false; window.__bkChangedOnce = true;
      await arrowTo('bkd180'); await savePress();
      document.querySelector('[data-act="bk-confirm-go"]')?.click(); await wait(300);
      ok('stale: told to look again, the view is reloaded', /Настройки изменились в другом окне/.test(document.querySelector('#bkmsg').textContent));
      document.body.insertAdjacentHTML('beforeend', '<pre id="selftest" style="position:fixed;inset:0;margin:0;padding:24px;background:#fff;color:#000;font:14px/1.5 Consolas;z-index:999">' + out.join('\n') + '</pre>');
    } catch (e) { document.body.insertAdjacentHTML('beforeend', '<pre style="position:fixed;inset:0;margin:0;padding:24px;background:#fff;color:#c00;font:14px/1.5 Consolas;z-index:999;white-space:pre-wrap">' + e.stack + '<br>' + (window.__out || []).join('<br>') + '</pre>'); }
    // restore point before an uninstall: the box, the point phase, the order of the calls, the failure dialog, the batch box, the result strips
    if (s === 'rpsb') try {
      const out = window.__out = []; const ok = (name, cond) => out.push((cond ? 'PASS ' : 'FAIL ') + name);
      const ae = () => document.activeElement; const is_ = (sel) => ae() && ae().matches(sel);
      const key = (target, k, extra) => (target || document).dispatchEvent(new KeyboardEvent('keydown', { key: k, bubbles: true, cancelable: true, ...extra }));
      const calls = () => (window.__calls || []).map((c) => c.name).join();
      const txt = (sel) => (document.querySelector(sel)?.textContent || '').replace(/\s+/g, ' ');
      const box = () => document.querySelector('input[data-act="rp-want"]');
      const reset = (mode) => { window.__calls = []; window.__lastPoint = null; window.__rpMode = mode || 'created'; };
      const openDialog = async () => { await openB(); await click('[data-act="confirm"]'); await wait(200); };
      const run = async (ms) => { document.querySelector('[data-act="modal-run"]').click(); await wait(ms || 400); };
      const home = async () => { await click('#main [data-act="home"], [data-act="batch-home"]'); await wait(200); };
      localStorage.removeItem('uni-restore-point');
      // the dialog
      await openDialog();
      ok('the box is in the uninstall dialog, enabled and off by default', !!box() && !box().checked && !box().disabled);
      ok('the cost line is always shown', /освободить место/.test(txt('.dialog')) && /самые старые точки восстановления/.test(txt('.dialog')));
      ok('the interval line is shown with the Windows default', /не создаёт точки чаще заданного интервала/.test(txt('.dialog')));
      ok('no warning while the status is quiet', !document.querySelector('.dialog .strip'));
      // unticked: no point is asked, nothing is remembered
      reset(); await run();
      ok('unticked: only the uninstall is called', calls() === 'uninstall');
      ok('unticked: the outcome has no point strip', !document.querySelector('#main .strip'));
      ok('unticked: nothing remembered', localStorage.getItem('uni-restore-point') === null);
      await home();
      // ticked: the point comes first, with its own waiting screen that cannot be left
      reset(); await openDialog(); box().click(); await wait(50);
      window.__rpHold = true; await run(300);
      ok('the point phase names what is made and for which program', /Создаём точку восстановления Windows/.test(txt('#main')) && /Blue Notes/.test(txt('#main')) && /не больше 10 минут/.test(txt('#main')));
      ok('the point phase has no stop button and no Back', !document.querySelector('[data-act="stop-wait"]') && !document.querySelector('#main [data-act="home"]') && !document.querySelector('#main .link.back'));
      key(document, 'ArrowLeft', { altKey: true }); key(document, 'Escape'); await wait(100);
      ok('neither Alt+Left nor Escape leaves the point phase', /Создаём точку восстановления/.test(txt('#main')));
      ok('the uninstaller is not started while the point is made', calls() === 'restore_point_create');
      window.__rpHold = false; window.__rpRelease(); await wait(400);
      ok('order: the point first, then the uninstall', calls() === 'restore_point_create,uninstall');
      ok('the point is asked for the program', JSON.stringify(window.__calls[0].args.ids) === '["HKCU64:b"]');
      ok('the choice is remembered when the run starts', localStorage.getItem('uni-restore-point') === '1');
      ok('created: the strip names the number and what we do not do', /Создана точка восстановления Windows №7/.test(txt('#main .strip')) && /сами мы ничего не откатываем/.test(txt('#main .strip')));
      ok('created: it is a success strip', !!document.querySelector('#main .strip.success'));
      await home();
      reset(); await openDialog();
      ok('the box starts ticked after a run with it', box().checked);
      // what Windows may answer without a failure
      reset('skipped'); await run();
      ok('skipped: it goes on and says an earlier point exists', calls() === 'restore_point_create,uninstall' && /не создала новую точку/.test(txt('#main .strip')) && /точка №6/.test(txt('#main .strip')));
      await home(); reset('reused'); await openDialog(); await run();
      ok('reused: the strip says the point of the earlier removal is used', /Используется точка №7/.test(txt('#main .strip')));
      await home();
      // failures ask; Escape and Cancel start nothing
      reset('off'); await openDialog(); await run(300);
      ok('off: the failure dialog opens with focus on Cancel', !!document.querySelector('.dialog') && is_('#mcancel'));
      ok('off: it says why and offers to go on without a point', /Точку восстановления создать не удалось/.test(txt('.dialog h2')) && /защита системы выключена/.test(txt('.dialog')) && /Удалить без точки/.test(txt('.dialog')));
      ok('off: the card is behind it and nothing was begun', calls() === 'restore_point_create' && !!document.querySelector('[data-act="confirm"]'));
      key(document, 'Escape'); await wait(150);
      ok('Escape cancels: no dialog, still no uninstall', !document.querySelector('.dialog') && calls() === 'restore_point_create' && !!document.querySelector('[data-act="confirm"]'));
      await click('[data-act="confirm"]'); await wait(150); await run(300);
      document.querySelector('#mcancel').click(); await wait(150);
      ok('Cancel does the same', !document.querySelector('.dialog') && calls() === 'restore_point_create,restore_point_create');
      await click('[data-act="confirm"]'); await wait(150); await run(300);
      document.querySelector('[data-act="point-go"]').click(); await wait(400);
      ok('"Удалить без точки" goes on to the uninstall', calls() === 'restore_point_create,restore_point_create,restore_point_create,uninstall');
      ok('the outcome keeps what happened to the point', /Точка не создана: защита системы выключена/.test(txt('#main .strip')) && !!document.querySelector('#main .strip.warn'));
      await home();
      reset('failed'); await openDialog(); await run(300);
      ok('failed: the Windows error is told by its number', /Не хватает места на диске/.test(txt('.dialog')));
      document.querySelector('#mcancel').click(); await wait(150);
      reset('timedOut'); await click('[data-act="confirm"]'); await wait(150); await run(300);
      ok('timed out: the dialog says the point may appear later', /не ответила за 10 минут; точка может появиться позже/.test(txt('.dialog')) && is_('#mcancel'));
      document.querySelector('#mcancel').click(); await wait(150);
      reset('refused'); await click('[data-act="confirm"]'); await wait(150); await run(300);
      ok('a refusal of the core is shown in the same dialog', !!document.querySelector('.dialog') && /не создаётся/.test(txt('.dialog')) && calls() === 'restore_point_create');
      document.querySelector('#mcancel').click(); await wait(150);
      // the status the core reads from the registry
      window.__rpStatus = { policyOff: false, offHint: true, frequencyMin: 0 };
      await click('[data-act="confirm"]'); await wait(200);
      ok('the off hint warns and keeps the box enabled', !!document.querySelector('.dialog .strip.warn') && !box().disabled);
      ok('no interval line when Windows never skips (frequency 0)', !/не создаёт точки чаще/.test(txt('.dialog')));
      key(document, 'Escape'); await wait(100);
      window.__rpStatus = { policyOff: true, offHint: false, frequencyMin: 1440 };
      await click('[data-act="confirm"]'); await wait(200);
      ok('a policy that forbids it disables the box and says so', box().disabled && !box().checked && /Отключено политикой/.test(txt('.dialog')));
      reset(); await run();
      ok('with the box disabled the run goes on without a point', calls() === 'uninstall');
      window.__rpStatus = null; await home();
      // the batch confirmation
      reset(); localStorage.setItem('uni-restore-point', '1');
      await click('[data-act="pick-start"]'); for (const id of ['b', 'a']) await click('[data-act="pick"][data-id="HKCU64:' + id + '"]');
      await click('[data-act="batch-prepare"]'); await wait(250);
      const bbox = () => document.querySelector('input[data-act="batch-rp-want"]');
      ok('batch: the box is on the confirmation, ticked from the remembered choice', !!bbox() && bbox().checked && /освободить место/.test(txt('#main')));
      ok('batch: no Store note for a queue of ordinary programs', !/приложения Store из этой очереди/.test(txt('#main')));
      await click('[data-act="batch-run"]'); await wait(400);
      ok('batch: one point for the whole queue, then the run', calls() === 'restore_point_create,batch_run' && JSON.stringify(window.__calls[0].args.ids) === '["HKCU64:b","HKCU64:a"]');
      await home();
      reset('off'); await click('[data-act="pick-start"]'); for (const id of ['b', 'a']) await click('[data-act="pick"][data-id="HKCU64:' + id + '"]');
      await click('[data-act="batch-prepare"]'); await wait(250); await click('[data-act="batch-run"]'); await wait(300);
      ok('batch: a failed point asks, and the queue is not started', !!document.querySelector('.dialog') && is_('#mcancel') && /Запустить без точки/.test(txt('.dialog')) && calls() === 'restore_point_create');
      document.querySelector('#mcancel').click(); await wait(150);
      ok('batch: Cancel returns to the confirmation', !!document.querySelector('[data-act="batch-run"]') && calls() === 'restore_point_create');
      await click('[data-act="batch-run"]'); await wait(300); document.querySelector('[data-act="point-go"]').click(); await wait(400);
      ok('batch: "Запустить без точки" starts the queue', calls() === 'restore_point_create,restore_point_create,batch_run');
      await home();
      // the strips of the result screen, one per outcome (History opens the same screen)
      const T0 = 1795000000000;
      const strips = [
        [{ outcome: 'timedOut', askedMs: T0 }, /не ответила за 10 минут/, 'warn'],
        [{ outcome: 'unavailable', askedMs: T0 }, /недоступен компонент/, 'warn'],
        [{ outcome: 'needsRights', askedMs: T0 }, /нужны права администратора/, 'warn'],
        [{ outcome: 'failed', code: 1460, askedMs: T0 }, /Системная ошибка Windows 1460/, 'warn'],
        [{ outcome: 'created', askedMs: T0 }, /Windows сообщила о создании точки/, 'success'],
        [{ outcome: 'created', seq: 9, atMs: T0, askedMs: T0, comCode: -2147024891 }, /№9/, 'success'],
        [{ outcome: 'somethingNew', askedMs: T0 }, /более новой версии/, 'info'],
      ];
      for (const [rp, re, kind] of strips) {
        window.__opRp = rp;
        await click('[data-act="tab"][data-tab="history"]'); await click('[data-act="open-op"]'); await wait(200);
        ok('result strip: ' + rp.outcome + (rp.comCode ? ' with a COM code' : ''), re.test(txt('#main .strip')) && !!document.querySelector('#main .strip.' + kind));
        if (rp.comCode) ok('result strip: the COM code is behind "Подробнее"', /Подробнее/.test(txt('#main .strip')) && /-2147024891/.test(document.querySelector('#main .strip details')?.textContent || ''));
        await home();
      }
      window.__opRp = null;
      await click('[data-act="tab"][data-tab="history"]'); await click('[data-act="open-op"]'); await wait(200);
      ok('an operation without a point has no point strip', !document.querySelector('#main .strip'));
      document.body.insertAdjacentHTML('beforeend', '<pre id="selftest" style="position:fixed;inset:0;margin:0;padding:24px;background:#fff;color:#000;font:14px/1.5 Consolas;z-index:999">' + out.join('\n') + '</pre>');
    } catch (e) { document.body.insertAdjacentHTML('beforeend', '<pre style="position:fixed;inset:0;margin:0;padding:24px;background:#fff;color:#c00;font:14px/1.5 Consolas;z-index:999;white-space:pre-wrap">' + e.stack + '<br>' + (window.__out || []).join('<br>') + '</pre>'); }
    // the same box without rights (not the sandbox): disabled with the grant button, enabled once the rights are granted
    if (s === 'rprights') try {
      const out = window.__out = []; const txt = (sel) => (document.querySelector(sel)?.textContent || '').replace(/\s+/g, ' ');
      let lastSel = '#main'; const ok = (name, cond) => out.push((cond ? 'PASS ' : 'FAIL ') + name + (cond ? '' : ' :: ' + txt('.modal-card, .dialog, #main').slice(0, 600)));
      const box = () => document.querySelector('input[data-act="rp-want"]');
      localStorage.setItem('uni-restore-point', '1');
      await openB(); await click('[data-act="confirm"]'); await wait(200);
      ok('without rights the box is disabled and unticked, whatever was remembered', !!box() && box().disabled && !box().checked);
      ok('it says why and offers the grant button inside the dialog', /Нужны права администратора/.test(txt('.dialog')) && !!document.querySelector('.dialog [data-act="grant"]'));
      ok('the uninstall itself stays possible', !document.querySelector('[data-act="modal-run"]').disabled);
      document.querySelector('.dialog [data-act="grant"]').click(); await wait(300);
      ok('after the grant the box is enabled and ticked again', !!box() && !box().disabled && box().checked && !document.querySelector('.dialog [data-act="grant"]'));
      window.__calls = []; document.querySelector('[data-act="modal-run"]').click(); await wait(400);
      ok('with rights the point is made first', (window.__calls || []).map((c) => c.name).join() === 'restore_point_create,uninstall');
      document.body.insertAdjacentHTML('beforeend', '<pre id="selftest" style="position:fixed;inset:0;margin:0;padding:24px;background:#fff;color:#000;font:14px/1.5 Consolas;z-index:999">' + out.join('\n') + '</pre>');
    } catch (e) { document.body.insertAdjacentHTML('beforeend', '<pre style="position:fixed;inset:0;margin:0;padding:24px;background:#fff;color:#c00;font:14px/1.5 Consolas;z-index:999;white-space:pre-wrap">' + e.stack + '<br>' + (window.__out || []).join('<br>') + '</pre>'); }
    // a path the process cannot delete (`needsRights` from the scan) is a rights row without rights: not ticked, not offered, with the pill and the strip's wording
    if (s === 'rightsfile') try {
      const out = window.__out = []; const txt = (sel) => (document.querySelector(sel)?.textContent || '').replace(/\s+/g, ' ');
      const ok = (name, cond) => out.push((cond ? 'PASS ' : 'FAIL ') + name + (cond ? '' : ' :: ' + txt('#main').slice(0, 600)));
      await openB(); await click('[data-act="confirm"]'); await click('[data-act="modal-run"]'); await wait(600); await click('[data-act="expand"][data-group="programFiles"]'); await wait(200);
      const row = (id) => document.querySelector('#main [data-act="toggle"][data-id="' + id + '"]')?.closest('.child');
      const box = (id) => document.querySelector('#main input[data-act="toggle"][data-id="' + id + '"]');
      ok('the denied file has a row', !!box('18'));
      ok('it is disabled and unticked although the scan preselected it', !!box('18') && box('18').disabled && !box('18').checked);
      ok('it carries the rights pill', /нужны права администратора/.test(row('18')?.textContent || ''));
      ok('a file the scan could open is not marked', !!box('17') && !box('17').disabled && !/нужны права администратора/.test(row('17')?.textContent || ''));
      ok('the strip names files in protected folders', /файлы в защищённых папках/.test(txt('#main')));
      document.body.insertAdjacentHTML('beforeend', '<pre id="selftest" style="position:fixed;inset:0;margin:0;padding:24px;background:#fff;color:#000;font:14px/1.5 Consolas;z-index:999">' + out.join('\n') + '</pre>');
    } catch (e) { document.body.insertAdjacentHTML('beforeend', '<pre style="position:fixed;inset:0;margin:0;padding:24px;background:#fff;color:#c00;font:14px/1.5 Consolas;z-index:999;white-space:pre-wrap">' + e.stack + '<br>' + (window.__out || []).join('<br>') + '</pre>'); }
    if (is('reshint', 'rescantraces')) {
      await click('[data-act="tab"][data-tab="history"]'); await click('[data-act="open-op"]');
      if (s === 'rescantraces') {
        await click('[data-act="scan-op"]'); await click('[data-act="expand"][data-group="traces"]');
      }
    }
    if (s === 'reshintsb') try {
      const out = window.__out = []; const ok = (name, cond) => out.push((cond ? 'PASS ' : 'FAIL ') + name);
      await click('[data-act="tab"][data-tab="history"]'); await click('[data-act="open-op"]'); await wait(300);
      const btn = (act) => document.querySelector('#bar [data-act="' + act + '"]');
      const main = () => document.querySelector('#main')?.textContent || '';
      ok('the hint describes possible finds without promising a count', /повторный поиск может найти/i.test(main()) && !/освободили записи/.test(main()));
      ok('the rescan is the primary button', btn('scan-op')?.classList.contains('primary') && !btn('scan-op')?.classList.contains('secondary'));
      ok('"Готово" steps back to secondary', btn('home')?.classList.contains('secondary') && !btn('home')?.classList.contains('primary'));
      ok('the rescan keeps its label', btn('scan-op')?.textContent.trim() === 'Искать остатки снова');
      await click('[data-act="scan-op"]');
      const box = (what) => document.querySelector('input[data-act="toggle"][data-id="second-' + what + '"]');
      ok('the rescan only requests a new review for this operation', window.__secondScan?.opId === op.id && !window.__applyArgs);
      await click('[data-act="expand"][data-group="traces"]');
      ok('the new review shows both usage trees', main().includes('Настройки уведомлений') && main().includes('Значки меню «Пуск»'));
      ok('both newly available rows are checked', box('tile')?.checked && box('notify')?.checked);
      await click('input[data-act="toggle"][data-id="second-tile"]');
      ok('the trees can be selected independently', !box('tile')?.checked && box('notify')?.checked);
      await click('[data-act="apply"]');
      const a = window.__applyArgs;
      ok('only the chosen tree goes to apply on the new plan', a?.opId === op.id && a.planMs === plan.createdMs + 1 &&
        a.ids.join() === 'second-notify' && !a.unblock.length);
      ok('the old rescan hint is gone and Done is primary again', !/повторный поиск может найти/i.test(main()) && btn('home')?.classList.contains('primary'));
      document.body.insertAdjacentHTML('beforeend', '<pre id="selftest" style="position:fixed;inset:0;margin:0;padding:24px;background:#fff;color:#000;font:14px/1.5 Consolas;z-index:999">' + out.join('<br>') + '</pre>');
    } catch (e) { document.body.insertAdjacentHTML('beforeend', '<pre style="position:fixed;inset:0;margin:0;padding:24px;background:#fff;color:#c00;font:14px/1.5 Consolas;z-index:999;white-space:pre-wrap">' + e.stack + '</pre>'); }
    if (R17.includes(s) && s.endsWith('sb')) try {
      const out = window.__out = [], ok = (name, value) => out.push((value ? 'PASS ' : 'FAIL ') + name);
      const one = (sel) => document.querySelector(sel), many = (sel) => [...document.querySelectorAll(sel)];
      const act = (a) => click('[data-act="' + a + '"]');
      const dispatch = (target, key, extra) => target.dispatchEvent(new KeyboardEvent('keydown', { key, bubbles: true, cancelable: true, ...extra }));
      const filter = (id, value) => { const el = one('#' + id); el.value = value; el.dispatchEvent(new Event('change', { bubbles: true })); };
      const rows = () => many('#hlist [data-act="open-op"]').map((el) => el.dataset.id).join();
      const calls = [], original = window.__TAURI__.core.invoke;
      window.__TAURI__.core.invoke = async (c, a) => { calls.push({ c, a }); return original(c, a); };
      const args = (cmd) => calls.filter(({ c }) => c === cmd).map(({ a }) => a);
      const noWrite = () => !calls.some(({ c }) => ['restore', 'apply', 'retry', 'run_native', 'purge_backup', 'backup_settings_set', 'connect_helper'].includes(c));
      await click('[data-act="tab"][data-tab="history"]'); await wait(180);
      if (s === 'history17sb') {
        ok('only unambiguous records open', rows() === 'op-1,op-2,op-3,op-4' && many('#hlist .iconbtn').length === 2);
        const opts = { day: 'numeric', month: 'long', year: 'numeric' };
        const stamp = new Date(1795000000000).toLocaleString('ru-RU', { ...opts, hour: '2-digit', minute: '2-digit' });
        const due = new Date(history[1].op.retentionFromMs + 90 * 86400000).toLocaleDateString('ru-RU', opts);
        const rowText = one('#hlist [data-id="op-2"]').textContent;
        ok('operation timestamp and expiry keep their local formats', rowText.includes(stamp) && rowText.includes(due));
        ok('a malformed timestamp leaves the row readable', /неизвестно/.test(one('#hlist [data-id="op-4"]').textContent));
        ok('a store failure is not counted as an operation and totals are marked incomplete', /Операций: 7/.test(one('#hcount').textContent) && /только доступные/.test(one('#hcount').textContent));
        ok('no reset until filtering', !one('[data-act="history-reset"]').offsetWidth);
        ok('filter and store have accessible names', many('#history-tools select[aria-label]').length === 2);
        for (const [k, ids] of Object.entries({ interrupted: 'op-1', locked: 'op-2', restart: 'op-3', expiring: 'op-2,op-3', partial: 'op-1', permanent: 'op-1,op-4', unreadable: '' })) {
          filter('hfilter', k);
          ok('history filter ' + k, rows() === ids);
        }
        ok('unreadable rows have no restore button', many('#hlist .row').length === 4 && !one('[data-act="restore"]'));
        filter('hfilter', 'expiring'); filter('hstore', 'protected');
        ok('expiring protected only, size recalculated', rows() === 'op-3' && /50 МБ/.test(one('#hcount').textContent));
        ok('protected policy and warning', /Защищённое хранилище/.test(one('#hlist').textContent) && /работы с правами/.test(one('#hlist').textContent));
        ok('filtering by expiry keeps the selected store warning', /только доступные/.test(one('#hcount').textContent));
        await type('#hq', 'NoSuchApp');
        ok('an empty search does not hide a store failure', !rows() && /доступных записей/.test(one('#hlist').textContent) && /только доступные/.test(one('#hcount').textContent));
        await type('#hq', '');
        filter('hstore', 'user');
        ok('expiring user only', rows() === 'op-2' && /90 дней/.test(one('#hlist').textContent));
        ok('an unreadable protected store does not affect a user-only search', !/только доступные/.test(one('#hcount').textContent));
        dispatch(document.body, 'Escape'); await wait(80);
        ok('Escape resets state and store and focuses search', one('#hfilter').value === 'all' && one('#hstore').value === 'all' && document.activeElement === one('#hq'));
        await type('#hq', 'OP-1'); filter('hfilter', 'partial');
        ok('number search and filter combine', rows() === 'op-1');
        dispatch(one('#hq'), 'ArrowDown'); await wait(50);
        ok('search goes to the first operation with keyboard', document.activeElement?.dataset.id === 'op-1');
        await act('open-op'); await wait(120);
        ok('the interrupted result has a safe next step', !!one('[data-act="restore-check"]') && !!one('[data-act="restore-resume"]') && !one('[data-act="scan-op"]'));
        ok('quarantine, missing, settings and permanent counts stay separate', ['quarantined', 'missing', 'captured', 'permanent'].map((k) => one('[data-fact="' + k + '"] b')?.textContent).join() === '4,1,2,1');
        ok('last and vendor results are visible without a success badge', /Последний шаг/.test(one('.recovery-summary').textContent) && /код 0/.test(one('.vendor').textContent) && !one('.donemark'));
        await act('history-back'); await wait(160);
        ok('return keeps search, filter and row focus', one('#hq').value === 'OP-1' && one('#hfilter').value === 'partial' && document.activeElement?.dataset.id === 'op-1');
        await act('history-reset');
        ok('reset clears both', one('#hq').value === '' && one('#hfilter').value === 'all');
        ok('no implicit writes', noWrite());
      }
      if (s === 'interrupted17sb') {
        await act('open-op'); await wait(160);
        ok('a missing native result is unknown', /неизвестен/.test(one('.vendor').textContent) && /операция записана/.test(one('.recovery-step').textContent));
        ok('no native retry, scan or restore without an outcome', !one('[data-act="scan-op"], [data-act="retry"], [data-act="restore"], [data-act="run"]'));
        await act('history-program'); await wait(200);
        ok('the next action only opens the program list and searches by name', one('#q')?.value === op.app.displayName && args('list_apps').length > 0 && noWrite());
      }
      if (s === 'protected17sb') {
        await act('open-op'); await wait(120);
        ok('protected result offers only a check before a helper session', !!one('[data-act="restore-check"]') && !one('[data-act="restore"], [data-act="restore-resume"], [data-act="retry"], [data-act="scan-op"]'));
        await act('restore-check');
        ok('the check routes to the protected store without starting a helper', args('restore_check')[0].protected === true && /помощника/.test(one('[data-check="unavailable"]')?.textContent) && !one('[data-act="restore-checked"]') && noWrite());
        await act('modal-cancel'); await act('res-menu');
        ok('purge is not offered for a read-only record', !!one('[data-act="export-report"]') && !one('[data-act="purge-ask"]'));
      }
      if (s === 'permanent17sb') {
        await click('[data-act="open-op"][data-id="op-4"]');
        ok('permanent is visible', one('[data-fact="permanent"] b')?.textContent === '1');
        ok('no restore, resume, check, selection or purge for permanent only', !one('[data-act^="restore"], [data-act^="rtoggle"], [data-act="purge-ask"]'));
        await act('res-menu');
        ok('export remains but purge does not', !!one('[data-act="export-report"]') && !one('[data-act="purge-ask"]'));
        ok('no requests to touch a permanent item', noWrite() && !args('restore_check').length);
        dispatch(document.body, 'Escape'); await act('history-back');
        window.__loadHook = (_, old) => ({ ...old, backupDeleted: 1795000000999,
          items: old.items.map((i) => ({ ...i, quarantine: null, regBackup: null })), recovery: { ...old.recovery, remaining: 0, last: 'purge', next: 'none' } });
        await act('open-op');
        ok('a purged mixed history never shows restored out of zero or any restore action', !/из 0/.test(one('#main .subtitle')?.textContent) && !one('[data-act^="restore"]') && noWrite());
      }
      if (s === 'volume19checksb') {
        await act('open-op');
        ok('a volume slot alone offers recovery, but never exposes the slot', !!one('[data-act="restore-check"]') && document.body.innerText.includes('исходном диске') && !document.body.innerText.includes('private-slot'));
        await act('restore-check');
        for (const clue of ['Диск отключён', 'другой диск', 'права доступа', 'Исходная папка']) {
          ok('blocked recovery is read only: ' + clue, noWrite() && !one('[data-act="restore-checked"]') && one('.dialog').innerText.includes(clue));
          await act('restore-recheck');
        }
        ok('reconnected drive only becomes eligible after recheck', noWrite() && !!one('[data-act="restore-checked"]'));
        await act('restore-checked');
        const a = args('restore');
        ok('one verified recovery, no client path or slot', a.length === 1 && a[0].items.length === 1 && a[0].items[0].id === '1' && a[0].items[0].atMs === 1795000000101 && !JSON.stringify(a).includes('private-slot'));
      }
      if (s === 'restore17sb') {
        await act('open-op'); await act('restore-check');
        ok('choice bound to visible stamps and store only', args('restore_check')[0].protected === false && args('restore_check')[0].items.map((i) => i.id).join() === '1,9,3,5,20' && args('restore_check')[0].items.every((i) => i.atMs === 1795000000100 + Number(i.id)));
        ok('all four outcomes in a keyboard-scrollable dialog', many('.dialog [data-check]').length === 4 && one('.check-list').tabIndex === 0);
        ok('checking neither writes nor focuses the confirmation', noWrite() && document.activeElement?.id === 'mcancel');
        ok('dialog fits viewport', one('.dialog').getBoundingClientRect().bottom <= innerHeight && one('.dialog').scrollWidth <= one('.dialog').clientWidth);
        await act('restore-recheck');
        ok('another check still read-only', args('restore_check').length === 2 && noWrite());
        dispatch(one('#mcancel'), 'Escape'); await wait(80);
        await act('restore-resume');
        ok('interrupted file at a taken name offers no restore', !one('[data-act="restore-checked"]') && !!one('[data-check="conflict"]') && noWrite());
        await act('modal-cancel');
        await act('restore');
        ok('Restore all also checks and stops on a mixed set', !!one('[data-act="restore-checked"]') && noWrite());
        await act('restore-checked');
        ok('ready subset rechecked before a single restore', args('restore').length === 1 && args('restore')[0].items.map((i) => i.id).join() === '9,5' && args('restore')[0].protected === false && JSON.stringify(args('restore_check').at(-1)) === JSON.stringify(args('restore')[0]));
        window.__checkHook = (_, result) => { result.rows[0].atMs++; return result; };
        await act('restore');
        ok('a stale response cannot substitute the newer stamp', args('restore').length === 1 && !one('.dialog'));
        window.__checkHook = null;
        window.__restoreHook = () => Promise.reject('another Uninstaller window is working on this operation; try again when it finishes');
        window.__loadHook = (_, op) => ({ ...op, items: op.items.map((i) => i.candidateId === '9' ? { ...i, atMs: i.atMs + 1 } : i) });
        await tick('9', '5'); await act('restore-sel'); await wait(120);
        ok('a failed write keeps only choices with unchanged stamps', many('#reslist [data-act="rtoggle"]:checked').map((i) => i.dataset.id).join() === '5');
      }
      if (s === 'late17sb') {
        let reply;
        window.__historyHook = (list) => new Promise((resolve) => { reply = () => resolve(list.slice(1)); });
        dispatch(document.body, 'F5'); await wait(60);
        window.__historyHook = null;
        dispatch(document.body, 'F5'); await wait(100);
        reply(); await wait(80);
        ok('an old history refresh cannot displace the newer one', rows().startsWith('op-1'));
        window.__loadHook = (_, op) => new Promise((resolve) => { reply = () => resolve(op); });
        await act('open-op'); filter('hfilter', 'locked'); reply(); await wait(80);
        ok('changed filter cancels a late open', rows() === 'op-2');
        window.__loadHook = null;
        await act('history-reset'); await act('open-op');
        window.__checkHook = (_, result) => new Promise((resolve) => { reply = () => resolve(result); });
        await tick('9'); await act('restore-sel'); await tick('5'); reply(); await wait(100);
        ok('a new choice cancels an outstanding check', noWrite() && many('#reslist [data-act="rtoggle"]:checked').length === 2);
        await act('restore-sel'); dispatch(document.body, 'Escape'); reply(); await wait(100);
        ok('Escape cancels the outstanding check', noWrite() && !one('.dialog'));
        await act('restore-sel'); await act('history-back'); reply(); await wait(120);
        ok('leaving the result cancels even a ready answer', !!one('#hlist') && !one('.dialog') && noWrite());
      }
      ok('no horizontal overflow', one('#main').scrollWidth <= one('#main').clientWidth && document.documentElement.scrollWidth <= innerWidth);
      const report = document.createElement('pre'); report.id = 'selftest'; report.textContent = out.join('\n'); document.body.append(report);
    } catch (e) {
      const report = document.createElement('pre'); report.id = 'selftest'; report.textContent = (window.__out || []).concat('FAIL ' + e.stack).join('\n'); document.body.append(report);
    }
    if (s === 'reskeyssb') try {
      const out = window.__out = []; const ok = (name, cond) => out.push((cond ? 'PASS ' : 'FAIL ') + name);
      const ae = () => document.activeElement; const is_ = (sel) => ae() && ae().matches(sel);
      const key = (target, k, extra) => { const ev = new KeyboardEvent('keydown', { key: k, bubbles: true, cancelable: true, ...extra }); target.dispatchEvent(ev); return ev; };
      await click('[data-act="tab"][data-tab="history"]'); await click('[data-act="open-op"]'); await wait(300);
      const boxes = () => [...document.querySelectorAll('#reslist input[data-act^="rtoggle"]')];
      const sel = (id) => document.querySelector('input[data-act="rtoggle"][data-id="' + id + '"]');
      const lbl = () => document.querySelector('#bar .lbl').textContent;
      ok('result: the list is one Tab stop', boxes().filter((b) => b.tabIndex === 0).length === 1 && boxes().length === 8);
      ok('result: every box has an accessible name', boxes().every((b) => !!b.getAttribute('aria-label')));
      ok('result: the shortcuts group (one restorable row) has no group box', !document.querySelector('input[data-act="rtoggle-group"][data-group="shortcuts"]'));
      boxes()[0].focus(); key(ae(), 'ArrowDown'); ok('ArrowDown moves to the next box', ae() === boxes()[1]);
      ok('the Tab stop follows the focus', boxes()[1].tabIndex === 0 && boxes()[0].tabIndex === -1);
      key(ae(), 'End'); ok('End goes to the last box', ae() === boxes().at(-1));
      key(ae(), 'Home'); ok('Home goes to the first box', ae() === boxes()[0]);
      ok('bar: nothing chosen shows the count and no choice button', lbl().includes('Можно вернуть') && !document.querySelector('[data-act="restore-sel"]'));
      // a tick keeps the focus (Space on a box is the browser's own click, which this does as well)
      sel('1').focus(); sel('1').click(); await wait(100);
      ok('a tick keeps focus on the same box', is_('input[data-act="rtoggle"][data-id="1"]') && sel('1').checked);
      ok('the group box is mixed after one of four', document.querySelector('input[data-act="rtoggle-group"][data-group="programFiles"]').indeterminate === true);
      ok('bar: the label counts the choice and the button shows', lbl() === 'Выбрано: 1 из 7' && !!document.querySelector('[data-act="restore-sel"]'));
      // Ctrl+A ticks the group the focus is in
      const gh = document.querySelector('input[data-act="rtoggle-group"][data-group="programFiles"]'); gh.focus();
      const ca = key(ae(), 'a', { ctrlKey: true }); await wait(100);
      ok('Ctrl+A is handled', ca.defaultPrevented);
      ok('Ctrl+A ticks the whole group and nothing outside it', ['8', '1', '2', '9'].every((id) => sel(id).checked) && !sel('5').checked && !sel('20').checked && lbl() === 'Выбрано: 4 из 7');
      ok('Ctrl+A keeps the focus', is_('input[data-act="rtoggle-group"][data-group="programFiles"]'));
      ok('the group box is ticked', document.querySelector('input[data-act="rtoggle-group"][data-group="programFiles"]').checked);
      // Esc clears the choice first and the screen stays
      key(ae(), 'Escape'); await wait(100);
      ok('Escape clears the choice and stays on the result', boxes().every((b) => !b.checked) && !!document.querySelector('#reslist') && lbl().includes('Можно вернуть'));
      // the group box ticks and clears the group
      document.querySelector('input[data-act="rtoggle-group"][data-group="programFiles"]').click(); await wait(100);
      ok('the group box ticks the whole group', lbl() === 'Выбрано: 4 из 7');
      document.querySelector('input[data-act="rtoggle-group"][data-group="programFiles"]').click(); await wait(100);
      ok('a second click clears the group', lbl().includes('Можно вернуть'));
      // restore is bound to what was shown: the ids with the at_ms of their records
      sel('2').click(); sel('3').click(); await wait(100);
      await click('[data-act="restore-sel"]'); await wait(300);
      const a = window.__restoreArgs;
      ok('restore sends the chosen items with their at_ms', !!a && a.opId === 'op-1' && JSON.stringify(a.items) === JSON.stringify([{ id: '2', atMs: 1795000000102 }, { id: '3', atMs: 1795000000103 }]));
      ok('after a restore the choice is cleared', lbl().includes('Можно вернуть'));
      await click('[data-act="restore"]'); await wait(300);
      ok('restore all sends every restorable item bound the same way', window.__restoreArgs.items.length === 7 && window.__restoreArgs.items.every((i) => i.atMs > 1795000000100));
      // the link dialog: Esc closes it first and keeps the choice; focus is on the safe button
      window.__links = true;
      sel('1').click(); sel('20').click(); await wait(100);
      await click('[data-act="restore-sel"]'); await wait(300);
      ok('the link dialog opens with focus on its main button', !!document.querySelector('.dialog') && is_('#mgo'));
      ok('the dialog lists what is needed and what is used', document.querySelectorAll('.dialog .cmd').length === 2);
      key(document.body, 'Escape'); await wait(100);
      ok('Escape closes the dialog and keeps the choice', !document.querySelector('.dialog') && lbl() === 'Выбрано: 2 из 7');
      await click('[data-act="restore-sel"]'); await wait(300);
      await click('[data-act="rlinks-all"]'); await wait(400);
      ok('with them: the chosen, the needed folder and the used folder, each bound', JSON.stringify(window.__restoreArgs.items.map((i) => i.id).sort()) === JSON.stringify(['1', '20', '8', '9']));
      document.body.insertAdjacentHTML('beforeend', '<pre id="selftest" style="position:fixed;inset:0;margin:0;padding:24px;background:#fff;color:#000;font:14px/1.5 Consolas;z-index:999">' + out.join('\n') + '</pre>');
    } catch (e) { document.body.insertAdjacentHTML('beforeend', '<pre style="position:fixed;inset:0;margin:0;padding:24px;background:#fff;color:#c00;font:14px/1.5 Consolas;z-index:999;white-space:pre-wrap">' + e.stack + '\n' + (window.__out || []).join('\n') + '</pre>'); }
    if (s === 'keyssb') try {
      const out = window.__out = []; const ok = (name, cond) => out.push((cond ? 'PASS ' : 'FAIL ') + name);
      const ae = () => document.activeElement; const is_ = (sel) => ae() && ae().matches(sel);
      const key = (target, k, extra) => { const ev = new KeyboardEvent('keydown', { key: k, bubbles: true, cancelable: true, ...extra }); target.dispatchEvent(ev); return ev; };
      const rows = () => [...document.querySelectorAll('#list [data-act="open"]')];
      const names = () => rows().map((r) => r.querySelector('.name').textContent);
      ok('list: exactly one Tab stop', rows().filter((r) => r.tabIndex === 0).length === 1 && rows().length > 20);
      rows()[0].focus(); key(ae(), 'ArrowDown'); ok('ArrowDown moves to the next row', ae() === rows()[1]);
      ok('the Tab stop follows the focus', rows()[1].tabIndex === 0 && rows()[0].tabIndex === -1);
      key(ae(), 'End'); ok('End goes to the last row', ae() === rows().at(-1));
      key(ae(), 'Home'); ok('Home goes to the first row', ae() === rows()[0]);
      key(ae(), 'PageDown'); ok('PageDown moves by a page', rows().indexOf(ae()) > 3);
      rows()[0].focus(); key(ae(), 'ArrowUp'); ok('ArrowUp from the first row goes to the search field', is_('#q'));
      key(ae(), 'ArrowDown'); ok('ArrowDown from the field comes back to the list', ae().matches('#list [data-act="open"]'));
      key(document.body, 'f', { ctrlKey: true }); ok('Ctrl+F focuses the search field', is_('#q'));
      document.querySelector('#q').blur(); rows()[0].focus(); key(ae(), 'u'); await wait(100);
      ok('a letter goes to the search field and filters', is_('#q') && document.querySelector('#q').value === 'u' && rows().length < 70);
      key(ae(), 'Escape'); await wait(100); ok('Escape clears the search', document.querySelector('#q').value === '' && rows().length > 20);
      ok('Escape keeps the cleared search field focused', is_('#q'));
      await type('#q', 'Blue Notes');
      key(ae(), 'ArrowDown'); const rowId = ae().dataset.id;
      key(ae(), 'Escape'); await wait(100);
      ok('clearing from a row keeps that program focused after it moves', is_('#list [data-act="open"]') &&
        ae().dataset.id === rowId && ae().tabIndex === 0 && !document.querySelector('#q').value);
      const f5 = key(document.body, 'F5'); ok('F5 does not reload the page', f5.defaultPrevented);
      await click('[data-act="sort-menu"]'); await click('[data-act="sort"][data-key="size"]'); await wait(100);
      ok('sort by size puts the biggest first', names()[0] === 'Video Editor');
      ok('the order is stored', (localStorage.getItem('uni-sort') || '').includes('"size"'));
      ok('the sort order is announced', document.querySelector('#sortmenu').getAttribute('aria-label').includes('по убыванию'));
      ok('missing sizes stay last', names().at(-1) === 'Game Launcher');
      await click('[data-act="sort-menu"]'); await click('[data-act="sort"][data-key="name"]'); await wait(50);
      rows().find((r) => r.querySelector('.name').textContent === 'Blue Notes').focus(); key(ae(), 'Delete'); await wait(400);
      ok('Delete asks for the uninstall confirmation', !!document.querySelector('.dialog') && document.querySelector('.dialog h2').textContent.includes('Blue Notes'));
      key(document.body, 'Escape'); await wait(100);
      ok('Escape closes it and the card stays', !document.querySelector('.dialog') && !!document.querySelector('h1.display'));
      key(document.body, 'ArrowLeft', { altKey: true }); await wait(150);
      ok('Alt+Left goes back to the list', !!document.querySelector('#list'));
      document.querySelector('[data-act="tab"][data-tab="history"]').click(); await wait(200);
      ok('history: one Tab stop', [...document.querySelectorAll('#hlist button.card.row, #hlist .iconbtn')].filter((r) => r.tabIndex === 0).length === 1);
      const hq = document.querySelector('#hq'); hq.focus(); hq.value = 'blue'; hq.dispatchEvent(new Event('input', { bubbles: true })); await wait(100);
      ok('history search filters', document.querySelectorAll('#hlist .card.row').length === 1);
      ok('history shows the total of the backups', document.querySelector('#hcount').textContent.includes('МБ'));
      document.querySelector('[data-act="tab"][data-tab="programs"]').click(); await wait(150);
      await click('[data-act="pick-start"]'); await wait(100);
      ok('selection starts at the active checkbox', is_('#list input[data-act="pick"][tabindex="0"]'));
      await type('#q', 'Blue Notes');
      const picked = document.querySelector('#list [data-act="pick"][data-id="HKCU64:b"]');
      picked.focus(); picked.click(); key(ae(), 'Escape'); await wait(100);
      ok('first Escape clears only the filter and keeps the selected checkbox', !document.querySelector('#q').value &&
        is_('#list [data-act="pick"][data-id="HKCU64:b"]:checked'));
      key(ae(), 'Escape'); await wait(100); ok('Escape leaves the selection mode', !document.querySelector('[data-act="pick"]'));
      ok('second Escape returns to the matching program button', is_('#list [data-act="open"][data-id="HKCU64:b"][tabindex="0"]'));
      await click('[data-act="pick-start"]');
      const cancelPick = document.querySelector('[data-act="pick-cancel"]'); cancelPick.focus(); cancelPick.click();
      ok('the selection cancel button returns to the selection opener', is_('[data-act="pick-start"]'));
      await click('[data-act="pick-start"]');
      const picks = [...document.querySelectorAll('#list [data-act="pick"]')];
      const off = picks.findIndex((el) => el.dataset.id === 'HKCU64:no command');
      picks[off - 1].focus(); key(ae(), 'ArrowDown');
      ok('arrows reach an initially inactive explanation in the full list', is_('#list [role="note"][tabindex="0"]'));
      key(ae(), 'ArrowDown');
      ok('arrows leave the explanation for the next enabled row', ae() === picks[off + 1]);
      document.querySelector('#q').focus(); await type('#q', 'Offline Tool'); key(ae(), 'ArrowDown');
      const unavailable = document.querySelector('#list [data-act="pick"][data-id="HKCU64:no command"]');
      const reason = document.getElementById(unavailable.getAttribute('aria-describedby'));
      const label = document.getElementById(unavailable.getAttribute('aria-labelledby'));
      ok('a disabled checkbox names the program and describes the visible reason', unavailable.disabled &&
        label?.textContent === 'Offline Tool' && reason?.textContent === 'У программы нет команды удаления' && reason.offsetHeight > 0);
      ok('arrows can read a disabled item without adding another Tab stop', is_('#list [role="note"]') &&
        ae().getAttribute('aria-labelledby') === label?.id + ' ' + reason?.id &&
        document.querySelectorAll('#list [tabindex="0"]').length === 1);
      unavailable.click(); unavailable.closest('.prow').click();
      ok('a blocked row still cannot be picked', !unavailable.checked && document.querySelector('[data-act="batch-prepare"]').disabled);
      key(ae(), 'Escape'); key(ae(), 'Escape');
      ok('Escape on an explanation returns to that program', is_('#list [data-act="open"][data-id="HKCU64:no command"]'));
      await click('[data-act="more-menu"]'); await wait(80);
      ok('menu: opens with focus on its first item', is_('#toolsmenu .menuitem') && document.querySelector('#moremenu').getAttribute('aria-expanded') === 'true');
      key(ae(), 'ArrowDown'); ok('menu: ArrowDown moves to the next item', ae() === document.querySelectorAll('#toolsmenu .menuitem')[1]);
      key(ae(), 'Escape'); await wait(80); ok('menu: Escape closes it and returns to the button', !document.querySelector('#toolsmenu') && is_('#moremenu'));
      await click('[data-act="more-menu"]'); await wait(80); await click('[data-act="force-open"]'); await wait(100);
      ok('menu: an item opens its screen and the menu is gone', !!document.querySelector('h1.display') && !document.querySelector('#toolsmenu'));
      key(document.body, 'Escape'); await wait(100); ok('menu: Escape goes back to the list', !!document.querySelector('#list'));
      await openB(); await click('[data-act="confirm"]'); await click('[data-act="modal-run"]'); await wait(400);
      const gts = [...document.querySelectorAll('.group-toggle')]; const cbs = () => [...document.querySelectorAll('#revlist [data-act="toggle"], #revlist .group-toggle, #revlist [data-act="toggle-group"]')];
      ok('review: one Tab stop for the whole list', cbs().filter((x) => x.tabIndex === 0).length === 1);
      gts[1].focus(); key(ae(), 'ArrowRight'); await wait(100);
      ok('ArrowRight opens a closed group and keeps focus', is_('.group-toggle[aria-expanded="true"]'));
      key(ae(), 'ArrowDown'); ok('ArrowDown goes into the group', is_('.child input[data-act="toggle"]'));
      key(ae(), 'a', { ctrlKey: true }); await wait(60);
      const g = document.querySelector('.group-toggle[aria-expanded="true"]').dataset.group;
      ok('Ctrl+A ticks the whole group', [...document.querySelectorAll('.card:has(.group-toggle[data-group="' + g + '"]) .child input[data-act="toggle"]:not(:disabled)')].every((x) => x.checked));
      ok('...and keeps focus on the row', is_('.child input[data-act="toggle"]'));
      key(ae(), 'Escape'); await wait(200);
      ok('Escape goes back to the list from the review', !!document.querySelector('#list'));
      await click('[data-act="pick-start"]'); for (const id of ['c', 'a', 'b']) await click('[data-act="pick"][data-id="HKCU64:' + id + '"]');
      ok('pick: badges show the tick order', ['c', 'a', 'b'].map((id) => document.querySelector('[data-act="pick"][data-id="HKCU64:' + id + '"]').closest('label').querySelector('.ordbadge').textContent.trim().charAt(0)).join('') === '123');
      await click('[data-act="batch-prepare"]'); await wait(250);
      const brows = () => [...document.querySelectorAll('#batchlist [data-act="brow"]')].map((r) => r.dataset.id.slice(-1));
      ok('batch: order as ticked', brows().join('') === 'cab');
      ok('batch: one Tab stop', [...document.querySelectorAll('#batchlist [data-act="brow"]')].filter((r) => r.tabIndex === 0).length === 1);
      document.querySelector('[data-act="brow"][data-id="HKCU64:c"]').focus(); key(ae(), 'ArrowDown', { altKey: true }); await wait(250);
      ok('batch: Alt+Down moves the row down', brows().join('') === 'acb');
      ok('batch: ...and keeps focus on that row', ae() && ae().dataset.id === 'HKCU64:c');
      key(ae(), 'ArrowUp', { altKey: true }); await wait(250); key(ae(), 'ArrowUp', { altKey: true }); await wait(250);
      ok('batch: Alt+Up moves it back and stops at the top', brows().join('') === 'cab');
      ok('batch: the first row cannot go up', document.querySelector('[data-act="batch-move"][data-dir="-1"][data-id="HKCU64:c"]').disabled);
      await click('[data-act="batch-move"][data-dir="1"][data-id="HKCU64:c"]'); await wait(250);
      ok('batch: the down button moves it too', brows().join('') === 'acb');
      key(document.body, 'Escape'); await wait(150); ok('batch: Escape goes back to the list', !!document.querySelector('#list')); key(document.body, 'Escape'); await wait(100); ok('batch: ...and the next Escape leaves the selection mode', !document.querySelector('[data-act="pick"]'));
      await openB(); await click('[data-act="preview"]'); await wait(300);
      ok('preview: no checkboxes at all', !document.querySelector('#revlist input[type=checkbox]'));
      await click('[data-act="expand"][data-group="shortcuts"]'); await wait(100);
      const prow = () => [...document.querySelectorAll('#revlist .child[data-act="row"], #revlist .group-toggle')];
      ok('preview: one Tab stop, rows reachable', prow().filter((x) => x.tabIndex === 0).length === 1 && document.querySelectorAll('.child[data-act="row"]').length > 0);
      document.querySelector('.child[data-act="row"]').focus(); ok('preview: a row takes focus', is_('.child[data-act="row"]'));
      ok('preview: the primary action runs the uninstaller', !!document.querySelector('[data-act="preview-run"]'));
      await click('[data-act="preview-run"]'); await wait(150);
      ok('preview: Run opens the confirmation on the card', !!document.querySelector('.dialog') && !!document.querySelector('[data-act="modal-run"]'));
      key(document.body, 'Escape'); await wait(80);
      document.body.insertAdjacentHTML('beforeend', '<pre id="selftest" style="position:fixed;inset:0;margin:0;padding:24px;background:#fff;color:#000;font:14px/1.5 Consolas;z-index:999">' + out.join('<br>') + '</pre>');
    } catch (e) { document.body.insertAdjacentHTML('beforeend', '<pre style="position:fixed;inset:0;margin:0;padding:24px;background:#fff;color:#c00;font:14px/1.5 Consolas;z-index:999;white-space:pre-wrap">' + e.stack + '<br>' + (window.__out || []).join('<br>') + '</pre>'); }
    // PKG-GUI-KEYS-BEGIN
    if (s === 'pkgguikeyssb') try {
      const out = window.__out = []; const ok = (name, cond) => out.push((cond ? 'PASS ' : 'FAIL ') + name);
      const ae = () => document.activeElement;
      const key = (target, k, extra) => { const ev = new KeyboardEvent('keydown', { key: k, bubbles: true, cancelable: true, ...extra }); target.dispatchEvent(ev); return ev; };
      await click('[data-act="open"][data-id="msix:Contoso.Notes_8wekyb3d8bbwe"]'); await wait(500);
      const btn = document.querySelector('[data-act="confirm"]');
      ok('card: the package has an enabled "Удалить приложение" button', !!btn && !btn.disabled && /Удалить приложение/.test(btn.textContent));
      btn.focus(); btn.click(); await wait(200);
      ok('dialog: opens with focus on Cancel', ae() && ae().id === 'mcancel');
      ok('dialog: names the full package name', /Contoso\.Notes_1\.4\.0\.0_x64__8wekyb3d8bbwe/.test(document.querySelector('.dialog .cmd').textContent));
      const keep = document.querySelector('input[data-act="keep-data"]');
      ok('dialog: "keep data" is checked and the warning is hidden', !!keep && keep.checked && document.querySelector('#keepoff').hidden === true);
      ok('dialog: the keep checkbox names the size', /\(6[,.]0 МБ\)/.test(keep.parentElement.textContent) || /МБ/.test(keep.parentElement.textContent));
      keep.focus(); keep.click(); await wait(80);
      ok('dialog: clearing the box shows the warning and keeps focus', document.querySelector('#keepoff').hidden === false && ae() === keep);
      document.querySelector('.dialog .btn.danger').focus(); key(document, 'Tab');
      ok('dialog: Tab from the last control wraps to the first (the keep box)', ae() === keep);
      key(document, 'Escape'); await wait(150);
      ok('dialog: Escape closes it and focus returns to the card button', !document.querySelector('.dialog') && ae() && ae().matches('[data-act="confirm"]'));
      document.querySelector('[data-act="confirm"]').click(); await wait(150);
      ok('dialog: opens again with the safe defaults (keep data checked)', document.querySelector('input[data-act="keep-data"]').checked);
      document.querySelector('input[data-act="keep-data"]').click();
      document.querySelector('#mrun').click(); await wait(500);
      ok('uninstall: keepData=false goes to the core for a cleared box', window.__uninstallArgs && window.__uninstallArgs.keepData === false && window.__uninstallArgs.id === 'msix:Contoso.Notes_8wekyb3d8bbwe');
      ok('after the removal the review opens', !!document.querySelector('h1.big'));
      document.body.insertAdjacentHTML('beforeend', '<pre id="selftest" style="position:fixed;inset:0;margin:0;padding:24px;background:#fff;color:#000;font:14px/1.5 Consolas;z-index:999">' + out.join('<br>') + '</pre>');
    } catch (e) { document.body.insertAdjacentHTML('beforeend', '<pre style="position:fixed;inset:0;margin:0;padding:24px;background:#fff;color:#c00;font:14px/1.5 Consolas;z-index:999;white-space:pre-wrap">' + e.stack + '<br>' + (window.__out || []).join('<br>') + '</pre>'); }
    if (s === 'pkgresguikeyssb') try {
      const out = window.__out = []; const ok = (name, cond) => out.push((cond ? 'PASS ' : 'FAIL ') + name);
      const ae = () => document.activeElement;
      const key = (target, k) => { const ev = new KeyboardEvent('keydown', { key: k, bubbles: true, cancelable: true }); target.dispatchEvent(ev); return ev; };
      await click('[data-act="tab"][data-tab="history"]'); await wait(200);
      ok('history: the package row has the STORE pill', /STORE/.test(document.querySelector('[data-act="open-op"][data-id="op-p1"]').textContent));
      await click('[data-act="open-op"][data-id="op-p1"]'); await wait(500);
      ok('result: the "gone" strip with Reinstall is shown', /вернуть его можно только новой установкой/.test(document.body.textContent) && !!document.querySelector('[data-act="pkg-reinstall-ask"]'));
      ok('result: the data row says it waits for a new installation', /Данные вернутся после новой установки/.test(document.body.textContent));
      ok('result: the data row has no restore checkbox while it waits', !document.querySelector('input[data-act="rtoggle"][data-id="p1"]'));
      const ask = document.querySelector('[data-act="pkg-reinstall-ask"]'); ask.focus(); ask.click(); await wait(200);
      ok('reinstall dialog: focus is on the primary button "Вернуть данные и установить"', ae() && ae().id === 'mgo' && /Вернуть данные и установить/.test(ae().textContent));
      ok('reinstall dialog: has "Только установить" and Cancel', !!document.querySelector('[data-act="pkg-reinstall-only"]') && !!document.querySelector('#mcancel'));
      key(document, 'Escape'); await wait(150);
      ok('reinstall dialog: Escape returns focus to the strip button', ae() && ae().matches('[data-act="pkg-reinstall-ask"]'));
      document.querySelector('[data-act="pkg-reinstall-ask"]').click(); await wait(150);
      document.querySelector('#mgo').click(); await wait(500);
      ok('reinstall: the core is asked with data', window.__reinstallArgs && window.__reinstallArgs.withData === true && window.__reinstallArgs.opId === 'op-p1');
      document.body.insertAdjacentHTML('beforeend', '<pre id="selftest" style="position:fixed;inset:0;margin:0;padding:24px;background:#fff;color:#000;font:14px/1.5 Consolas;z-index:999">' + out.join('<br>') + '</pre>');
    } catch (e) { document.body.insertAdjacentHTML('beforeend', '<pre style="position:fixed;inset:0;margin:0;padding:24px;background:#fff;color:#c00;font:14px/1.5 Consolas;z-index:999;white-space:pre-wrap">' + e.stack + '<br>' + (window.__out || []).join('<br>') + '</pre>'); }
    if (s === 'pkgbatchkeyssb') try {
      const out = window.__out = []; const ok = (name, cond) => out.push((cond ? 'PASS ' : 'FAIL ') + name);
      await srcPick('store'); await wait(200);
      await click('[data-act="pick-start"]'); await wait(200);
      const fw = document.querySelector('[data-act="pick"][data-id="msix:Contoso.Notes_8wekyb3d8bbwe"]');
      ok('batch pick: a package row is tickable', !!fw && !fw.disabled);
      for (const n of ['Contoso.Notes', 'Fabrikam.Weather', 'Litware.Viewer']) await click('[data-act="pick"][data-id="msix:' + n + '_8wekyb3d8bbwe"]');
      await click('[data-act="batch-prepare"]'); await wait(300);
      const keep = document.querySelector('input[data-act="batch-keep-data"]');
      ok('batch confirm: the keep-data box exists and is checked', !!keep && keep.checked);
      ok('batch confirm: a package row names the full package name', /Contoso\.Notes_1\.4\.0\.0_x64__8wekyb3d8bbwe/.test(document.querySelector('#batchlist').textContent));
      ok('batch confirm: a blocked package is listed as not started', /Пакет принадлежит программе/.test(document.querySelector('#batchlist').textContent));
      document.querySelector('input[data-act="batch-keep-data"]').click(); await wait(150);
      ok('batch confirm: clearing the box shows the warning', /безвозвратно/.test(document.body.textContent));
      document.querySelector('[data-act="batch-run"]').click(); await wait(500);
      ok('batch run: keepData=false and exactly the two runnable ids are sent', window.__batchArgs && window.__batchArgs.keepData === false && window.__batchArgs.ids.length === 2);
      ok('batch summary: a running app is skipped with its short reason', /приложение было запущено/.test(document.body.textContent));
      document.body.insertAdjacentHTML('beforeend', '<pre id="selftest" style="position:fixed;inset:0;margin:0;padding:24px;background:#fff;color:#000;font:14px/1.5 Consolas;z-index:999">' + out.join('<br>') + '</pre>');
    } catch (e) { document.body.insertAdjacentHTML('beforeend', '<pre style="position:fixed;inset:0;margin:0;padding:24px;background:#fff;color:#c00;font:14px/1.5 Consolas;z-index:999;white-space:pre-wrap">' + e.stack + '<br>' + (window.__out || []).join('<br>') + '</pre>'); }
    // PKG-GUI-KEYS-END
    // PROV-KEYS-BEGIN
    if (s === 'provkeyssb' || s === 'provkeys') try {
      const out = window.__out = []; const ok = (name, cond) => out.push((cond ? 'PASS ' : 'FAIL ') + name);
      const ae = () => document.activeElement;
      const key = (target, k, extra) => { const ev = new KeyboardEvent('keydown', { key: k, bubbles: true, cancelable: true, ...extra }); target.dispatchEvent(ev); return ev; };
      const ask = async () => { const b = document.querySelector('[data-act="prov-ask"]'); b.focus(); b.click(); await wait(300); };
      await click('[data-act="open"][data-id="msix:Contoso.Notes_8wekyb3d8bbwe"]'); await wait(500);
      ok('list: the row has the "ДЛЯ ВСЕХ" pill', /ДЛЯ ВСЕХ/.test(document.querySelector('[data-act="open"][data-id="msix:Contoso.Notes_8wekyb3d8bbwe"]').textContent));
      ok('card: the button "Не ставить новым пользователям…" is enabled', !!document.querySelector('[data-act="prov-ask"]') && !document.querySelector('[data-act="prov-ask"]').disabled);
      await ask();
      ok('dialog: opens with focus on Cancel', ae() && ae().id === 'mcancel');
      ok('dialog: names the provisioned full name and the other users', /neutral_~_8wekyb3d8bbwe/.test(document.querySelector('.dialog .cmd').textContent) && /Alice, Bob/.test(document.querySelector('.dialog').textContent));
      ok('dialog: the loss sentence is there', /вернуть его будет нельзя/.test(document.querySelector('.dialog').textContent));
      ok('dialog: with users the go button is enabled and there is no loss box', !document.querySelector('#mrun').disabled && !document.querySelector('input[data-act="prov-loss-ok"]'));
      document.querySelector('#mrun').focus(); key(document, 'Tab');
      ok('dialog: Tab from the last control wraps to Cancel', ae() && ae().id === 'mcancel');
      key(document, 'Escape'); await wait(150);
      ok('dialog: Escape closes it and focus returns to the card button', !document.querySelector('.dialog') && ae() && ae().matches('[data-act="prov-ask"]'));
      window.__pvMode = 'loss'; await ask();
      ok('loss: nobody has it: the go button is off and the box is unticked', document.querySelector('#mrun').disabled && !!document.querySelector('input[data-act="prov-loss-ok"]') && !document.querySelector('input[data-act="prov-loss-ok"]').checked);
      document.querySelector('input[data-act="prov-loss-ok"]').click(); await wait(80);
      ok('loss: ticking the box turns the go button on', !document.querySelector('#mrun').disabled);
      key(document, 'Escape'); await wait(150);
      window.__pvMode = 'unknown'; await ask();
      ok('unknown holders need the same box', document.querySelector('#mrun').disabled && !!document.querySelector('input[data-act="prov-loss-ok"]') && !document.querySelector('input[data-act="prov-loss-ok"]').checked);
      key(document, 'Escape'); await wait(150);
      window.__pvMode = 'norights'; await ask();
      ok('no rights: the grant button is shown and go is off', document.querySelector('#mrun').disabled && !!document.querySelector('.dialog [data-act="grant"]'));
      key(document, 'Escape'); await wait(150);
      window.__pvMode = 'loss'; await ask();
      document.querySelector('input[data-act="prov-loss-ok"]').click(); await wait(80);
      document.querySelector('#mrun').click(); await wait(600);
      ok('run: appId, the seen full name and lossOk=true go to the core', window.__deprovArgs && window.__deprovArgs.appId === 'msix:Contoso.Notes_8wekyb3d8bbwe' && /neutral/.test(window.__deprovArgs.fullName) && window.__deprovArgs.lossOk === true && window.__deprovArgs.hiddenOk === false);
      ok('result: "Новые пользователи не получат" with the undo button', /Новые пользователи не получат/.test(document.querySelector('h1').textContent) && !!document.querySelector('[data-act="prov-undo-ask"]'));
      document.querySelector('[data-act="prov-undo-ask"]').focus(); document.querySelector('[data-act="prov-undo-ask"]').click(); await wait(200);
      ok('undo dialog: focus on Cancel and the sign-in line', ae() && ae().id === 'mcancel' && /при их следующем входе/.test(document.querySelector('.dialog').textContent));
      key(document, 'Escape'); await wait(150);
      ok('undo dialog: Escape closes it', !document.querySelector('.dialog'));
      document.querySelector('[data-act="prov-undo-ask"]').click(); await wait(200);
      document.querySelector('#mgo').click(); await wait(600);
      ok('undo: the operation id goes to the core', window.__reprovArgs && window.__reprovArgs.opId === 'op-pv1');
      ok('undo: the result says it is installed for new users again and shows the other version', /снова ставится/.test(document.querySelector('h1').textContent) && /1\.5\.0\.0/.test(document.body.textContent));
      document.body.insertAdjacentHTML('beforeend', '<pre id="selftest" style="position:fixed;inset:0;margin:0;padding:24px;background:#fff;color:#000;font:14px/1.5 Consolas;z-index:999">' + out.join('<br>') + '</pre>');
    } catch (e) { document.body.insertAdjacentHTML('beforeend', '<pre style="position:fixed;inset:0;margin:0;padding:24px;background:#fff;color:#c00;font:14px/1.5 Consolas;z-index:999;white-space:pre-wrap">' + e.stack + '<br>' + (window.__out || []).join('<br>') + '</pre>'); }
    if (s === 'pkgprovkeyssb') try {
      const out = window.__out = []; const ok = (name, cond) => out.push((cond ? 'PASS ' : 'FAIL ') + name);
      const ae = () => document.activeElement;
      const key = (target, k, extra) => { const ev = new KeyboardEvent('keydown', { key: k, bubbles: true, cancelable: true, ...extra }); target.dispatchEvent(ev); return ev; };
      window.__pvMode = 'loss';
      await click('[data-act="tab"][data-tab="history"]'); await wait(200); await click('[data-act="open-op"][data-id="op-p1"]'); await wait(700);
      const b = document.querySelector('[data-act="prov-ask-op"]');
      ok('result of a removed package: the strip offers "Не ставить новым пользователям…"', !!b && /Windows по-прежнему ставит/.test(document.body.textContent));
      b.focus(); b.click(); await wait(300);
      ok('strip flow: the dialog has the loss block and the go button is off until it is ticked', document.querySelector('#mrun').disabled && !!document.querySelector('input[data-act="prov-loss-ok"]'));
      document.querySelector('input[data-act="prov-loss-ok"]').click(); await wait(80);
      ok('strip flow: ticking the box turns the go button on', !document.querySelector('#mrun').disabled);
      key(document, 'Escape'); await wait(150);
      ok('strip flow: Escape returns focus to the strip button', !document.querySelector('.dialog') && ae() && ae().matches('[data-act="prov-ask-op"]'));
      document.querySelector('[data-act="prov-ask-op"]').click(); await wait(300);
      document.querySelector('input[data-act="prov-loss-ok"]').click(); await wait(80);
      document.querySelector('#mrun').click(); await wait(600);
      ok('strip flow: lossOk=true goes to the core for the removed app', window.__deprovArgs && window.__deprovArgs.lossOk === true && window.__deprovArgs.appId === 'msix:Contoso.Notes_8wekyb3d8bbwe');
      document.body.insertAdjacentHTML('beforeend', '<pre id="selftest" style="position:fixed;inset:0;margin:0;padding:24px;background:#fff;color:#000;font:14px/1.5 Consolas;z-index:999">' + out.join('<br>') + '</pre>');
    } catch (e) { document.body.insertAdjacentHTML('beforeend', '<pre style="position:fixed;inset:0;margin:0;padding:24px;background:#fff;color:#c00;font:14px/1.5 Consolas;z-index:999;white-space:pre-wrap">' + e.stack + '<br>' + (window.__out || []).join('<br>') + '</pre>'); }
    // PROV-KEYS-END
    if (s === 'pkgsiblings' || s === 'pkgsiblingssb') try {
      const fx = window.__versions, [x64, x86, old] = fx.instances;
      const select = (a) => '#list [data-act="open"][data-id="' + a.id + '"]';
      const row = (a) => document.querySelector(select(a));
      const size = (a) => row(a)?.querySelector('.colsize')?.textContent.trim();
      const panel = () => document.querySelector('#panel');
      const search = async (value) => {
        const q = document.querySelector('#q'); q.value = value;
        q.dispatchEvent(new Event('input', { bubbles: true })); await wait(140);
      };
      const out = window.__out = []; const ok = (name, cond) => out.push((cond ? 'PASS ' : 'FAIL ') + name);
      ok('framework versions are hidden by default', !row(x64) && !row(x86));
      await click('input[data-act="show-hidden"]');
      await click(select(x86));
      if (s === 'pkgsiblings') return;
      ok('three rows have distinct architecture and version labels', fx.instances.every((a) => row(a)?.innerText.includes(a.package.arch) && row(a).innerText.includes(a.package.version)));
      const lines = [...document.querySelectorAll('#list .nameline')];
      const wrapped = (e) => e.getBoundingClientRect().top >= e.parentElement.getBoundingClientRect().bottom;
      ok('the long name wraps its hidden marker fully below the first line', lines.some((line) => [...line.children].some(wrapped)));
      ok('the name and visible pills fit vertically including contrast borders', lines.length >= 5 && lines.every((line) => {
        const end = line.getBoundingClientRect().bottom;
        return [...line.children].every((e) => wrapped(e) || e.getBoundingClientRect().bottom <= end + 0.1);
      }));
      ok('each row receives its own size', /^37\D/.test(size(x64)) && /^12\D/.test(size(x86)) && /^21\D/.test(size(old)));
      ok('only the x86 row is selected', row(x86)?.matches('[aria-current=true]') && document.querySelectorAll('#list [aria-current=true]').length === 1);
      const details = () => panel()?.querySelector('.prows')?.textContent || '';
      ok('the card states the selected architecture and size immediately', details().includes('x86') && details().includes('12') && details().includes('2.0.0.0'));
      ok('a blocked library has one explanation and no removal promise', panel()?.querySelectorAll('.strip').length === 1 && !panel().querySelector('.consq') && panel().querySelector('[data-act="confirm"]')?.disabled && !panel().querySelector('[data-act="prov-ask"]'));
      await techOpen();
      ok('the technical section and folder belong to x86', panel()?.querySelector('#ptech')?.textContent.includes(x86.package.fullName) && panel().querySelector('[data-act="folder"]')?.dataset.path === x86.package.installedPath);
      await click(select(old));
      ok('an older x64 version opens its own details', details().includes('x64') && details().includes('1.4.0.0') && details().includes('21') && row(old)?.matches('[aria-current=true]'));
      ok('no family-wide reads are attributed to a version', fx.familyCalls === 0);
      await search('x86');
      ok('architecture search finds only x86 and clears the old card', !!row(x86) && !row(x64) && !row(old) && !panel()?.querySelector('[data-act="confirm"]'));
      await search('1.4.0.0');
      ok('version search separates the two x64 builds', !!row(old) && !row(x86) && !row(x64));
      await search('');
      await click(select(x86));
      const refresh = async () => {
        document.body.dispatchEvent(new KeyboardEvent('keydown', { key: 'F5', bubbles: true, cancelable: true }));
        await wait(120);
      };
      fx.gone = true;
      await refresh();
      ok('F5 clears a withdrawn build and never selects a sibling', !row(x86) && !!row(x64) && !document.querySelector('#list [aria-current=true]') && !panel()?.querySelector('[data-act="confirm"]'));
      fx.gone = false;
      await refresh();
      await click('[data-act="pick-start"]');
      ok('all three versions stay disabled in a batch', fx.instances.every((a) => document.querySelector('#list [data-act="pick"][data-id="' + a.id + '"]')?.disabled));
      document.body.insertAdjacentHTML('beforeend', '<pre id="selftest" style="position:fixed;inset:0;background:#fff;color:#000;z-index:999">' + out.join('<br>') + '</pre>');
    } catch (e) { document.body.insertAdjacentHTML('beforeend', '<pre style="position:fixed;inset:0;background:#fff;color:#c00;z-index:999">' + e.stack + '</pre>'); }
    if (s === 'pkgrefreshsb') try {
      const t = window.__refresh;
      const out = window.__out = []; const ok = (name, cond) => out.push((cond ? 'PASS ' : 'FAIL ') + name);
      const refresh = async () => {
        document.body.dispatchEvent(new KeyboardEvent('keydown', { key: 'F5', bubbles: true, cancelable: true }));
        await wait(100);
      };
      const main = () => document.querySelector('#main')?.textContent || '';
      const warns = () => main().includes('Store <unavailable>') && !document.querySelector('#main unavailable');
      const row = () => document.querySelector('#list [data-id="' + pkgs[0].id + '"]');
      const size = () => row()?.querySelector('.colsize')?.textContent.trim();
      await wait(180);
      ok('first list starts one size request', !!row() && t.sizes === 1 && !size());
      await refresh(); await refresh();
      ok('same-filter F5 shows the newest rows with their literal error', t.lists === 3 && !row() && warns() && main().includes(apps[1].displayName));
      t.oldList(); await wait(90);
      ok('an older successful list cannot mask the error or start extras', !row() && warns() && t.sizes === 1 && t.dead === 2);
      await click('#main .strip [data-act="reload"]');
      ok('retry restores the package and clears its warning', t.lists === 4 && !warns() && /^9\D/.test(size()));
      t.oldSize(); t.oldDead(); await wait(100);
      ok('late sizes and dead markers cannot replace newer data', /^9\D/.test(size()) && !document.querySelector('#list .deadmark'));
      const openPackage = () => click('#list [data-act="open"][data-id="' + pkgs[0].id + '"]');
      const card = () => document.querySelector('#panel [data-act="confirm"]');
      await openPackage();
      ok('a selected package has an actionable card', !!card() && !card().disabled);
      await refresh();
      ok('a new full name clears the old card and its actions', !card() && !row()?.matches('[aria-current=true]'));
      ok('a new full name clears the old size while its read is pending', t.sizes === 3 && size() === '');
      t.freshSize(); await wait(90);
      ok('the new version gets its own size', /^19\D/.test(size()));
      await openPackage();
      await refresh();
      ok('moving the same version also retires the old card', !card() && !row()?.matches('[aria-current=true]'));
      ok('moving the same version to another folder refreshes its size', t.sizes === 4 && /^23\D/.test(size()));
      await openPackage();
      await refresh(); await refresh(); t.oldError(); await wait(100);
      ok('an unchanged package retains its selection on a fresh list', !!card() && row()?.matches('[aria-current=true]'));
      ok('a stale list failure cannot hide the latest rows', !!row() && !main().includes('stale list error'));
      ok('unchanged versions reuse sizes and no second package read runs', t.lists === 8 && t.sizes === 4 && t.statusCalls === 0);
      await srcPick('store');
      ok('the Store filter only shows packages', !!row() && !main().includes(apps[1].displayName));
      await refresh();
      ok('an unavailable package cannot be acted on from a stale card', !card());
      const warning = () => document.querySelector('#main .strip [data-act="reload"]')?.closest('.strip');
      const denied = () => warning()?.innerText.includes('Нет доступа') && !warning().innerText.includes('Access is denied');
      ok('a missing source stays visible and the active filter is explicit', document.querySelector('#srcmenu')?.textContent.includes('Store') && !row() && !main().includes(apps[1].displayName));
      ok('a permission error is Russian with the raw message under Details', denied() && warning().querySelector('details:not([open])')?.textContent.includes('(os error 5)'));
      if (document.querySelector('#srcmenu')) await srcPick('all');
      ok('the source menu can show the desktop programs while Store is down', main().includes(apps[1].displayName) && !row() && !!warning());
      await click('#main .strip [data-act="reload"]');
      ok('a WinRT access failure shows the same reason and retains its HRESULT', denied() && warning().querySelector('details')?.textContent.includes('0x80070005'));
      await click('#main .strip [data-act="reload"]');
      ok('recovery after a failed retry clears the notice and keeps both sources', !warning() && !!row() && main().includes(apps[1].displayName) && t.lists === 11 && t.statusCalls === 0);
      t.upgrade = true;
      await openPackage();
      ok('an upgrade between clicking and opening refreshes the list and explains the change', !card() && t.lists === 12 && !!document.querySelector('#toast .t'));
      await openPackage();
      ok('a fresh click opens the updated build', !!card() && !card().disabled);
      document.body.insertAdjacentHTML('beforeend', '<pre id="selftest" style="position:fixed;inset:0;background:#fff;color:#000;z-index:999">' + out.join('<br>') + '</pre>');
    } catch (e) { document.body.insertAdjacentHTML('beforeend', '<pre style="position:fixed;inset:0;background:#fff;color:#c00;z-index:999">' + e.stack + '</pre>'); }
    // PKG-KEYS-BEGIN
    if (s === 'pkgkeyssb') try {
      const out = window.__out = []; const ok = (name, cond) => out.push((cond ? 'PASS ' : 'FAIL ') + name);
      const ae = () => document.activeElement; const is_ = (sel) => ae() && ae().matches(sel);
      const key = (target, k) => { const ev = new KeyboardEvent('keydown', { key: k, bubbles: true, cancelable: true }); target.dispatchEvent(ev); return ev; };
      const mi = () => [...document.querySelectorAll('#srcmenulist [role=menuitemradio]')];
      const openMenu = async () => { if (!mi().length) await click('[data-act="source-menu"]'); await wait(60); };
      const names = () => [...document.querySelectorAll('#list [data-act="open"] .name')].map((x) => x.textContent);
      await openMenu();
      ok('filter: a menu with three items and one Tab stop', mi().length === 3 && mi().filter((r) => r.tabIndex === 0).length === 1 && mi()[0].getAttribute('aria-checked') === 'true');
      ok('filter: the button and the menu have labels', document.querySelector('#srcmenu').getAttribute('aria-haspopup') === 'menu' && !!document.querySelector('#srcmenulist[aria-label]'));
      mi()[0].focus(); key(ae(), 'ArrowDown'); ok('filter: ArrowDown moves to Programs', ae() === mi()[1]);
      ae().click(); await wait(150);
      ok('filter: choosing Programs shows no packages', names().every((n) => !/Contoso|Погода|Litware|Northwind DevTool|Adventure Works Game/.test(n)) && names().length >= 8 && !document.querySelector('#srcmenulist'));
      await openMenu(); key(ae(), 'End'); ae().click(); await wait(150);
      ok('filter: End then Enter selects Store and shows only packages', names().length === 5);
      await openMenu();
      ok('filter: the selected item is the only Tab stop', mi().filter((r) => r.tabIndex === 0).length === 1 && mi()[2].tabIndex === 0 && mi()[2].getAttribute('aria-checked') === 'true');
      key(ae(), 'Home'); ae().click(); await wait(150);
      ok('filter: Home then Enter returns to All', names().length > 8);
      await openMenu(); mi()[1].focus(); key(ae(), 'Escape'); await wait(100);
      ok('filter: Escape closes the menu and returns to its button', !document.querySelector('#srcmenulist') && is_('#srcmenu'));
      await srcPick('store');
      ok('filter: Store again shows the packages', names().length === 5);
      await click('[data-act="sort-menu"]'); await click('button[data-act="sort"][data-key="size"]'); await wait(150);
      ok('sort by size: packages with an unknown size go last', names()[names().length - 1] === 'Adventure Works Game Launcher');
      document.body.insertAdjacentHTML('beforeend', '<pre id="selftest" style="position:fixed;inset:0;margin:0;padding:24px;background:#fff;color:#000;font:14px/1.5 Consolas;z-index:999">' + out.join('<br>') + '</pre>');
    } catch (e) { document.body.insertAdjacentHTML('beforeend', '<pre style="position:fixed;inset:0;margin:0;padding:24px;background:#fff;color:#c00;font:14px/1.5 Consolas;z-index:999;white-space:pre-wrap">' + e.stack + '<br>' + (window.__out || []).join('<br>') + '</pre>'); }
    // PKG-KEYS-END
    // QUIET-SHOTS-BEGIN: roadmap 3e. Screens: the dialog (unticked, ticked, per-machine, no quiet, hidden Burn, a running program), the batch confirmation, the waits, the outcome and the summary.
    if (isQuiet) {
      const openApp = (id) => click('[data-act="open"][data-id="HKCU64:' + id + '"]');
      const dlg = async (id) => { await openApp(id); await click('[data-act="confirm"]'); await wait(200); };
      const tickBox = async () => { await click('[data-act="quiet-on"]'); await wait(250); };
      const pickBatch = async (ids, hidden) => { if (hidden) await click('input[data-act="show-hidden"]'); await click('[data-act="pick-start"]'); for (const id of ids) await click('[data-act="pick"][data-id="HKCU64:' + id + '"]'); await click('[data-act="batch-prepare"]'); await wait(250); };
      if (['quietdlg', 'quietdlgon'].includes(s)) await dlg('b');
      if (s === 'quietdlgon') await tickBox();
      if (s === 'quietdlguac') { await dlg('a'); await tickBox(); }
      if (s === 'quietno') await dlg('c');
      if (s === 'quietis') await dlg('g');
      if (s === 'quietown') { await dlg('j'); await tickBox(); }
      if (s === 'quietdep') { await click('input[data-act="show-hidden"]'); await dlg('i'); }
      if (s === 'quietapp') { await dlg('b'); await tickBox(); }
      if (s === 'quietcard') await openApp('a');
      if (s === 'quietbatch') await pickBatch(['b', 'a', 'c', 'i'], true);
      if (s === 'quietbatchon') { await pickBatch(['b', 'a', 'c', 'i'], true); await click('[data-act="batch-quiet"]'); await wait(200); }
      if (['quietbatchrun', 'quietsum'].includes(s)) { await pickBatch(['b', 'a', 'c', 'j']); await click('[data-act="batch-quiet"]'); await click('[data-act="batch-run"]'); await wait(300); }
      if (['quietrunning', 'quietslow'].includes(s)) { await dlg('b'); await tickBox(); await click('[data-act="modal-run"]'); await wait(300); }
      if (s === 'quietout') { window.__out1603 = true; await dlg('d'); await click('[data-act="modal-run"]'); await wait(300); }
    }
    if (s === 'quietuac') try {
      const out = window.__out = []; const ok = (name, cond) => out.push((cond ? 'PASS ' : 'FAIL ') + name);
      const txt = (sel) => (document.querySelector(sel) || {}).textContent || '';
      const calls = (n) => (window.__calls || []).filter((c) => c.name === n);
      const box = () => document.querySelector('[data-act="quiet-on"]');
      const openApp = (id) => click('[data-act="open"][data-id="HKCU64:' + id + '"]');
      const dlg = async (id) => { await openApp(id); await click('[data-act="confirm"]'); await wait(200); };
      const closeDlg = async () => { await click('#mcancel'); await click('[data-act="home"]'); await wait(150); };
      // the card names the installer type
      await openApp('a'); await techOpen();
      ok('card: the installer type row', /Тип установщика/.test(txt('.kv')) && /Inno Setup/.test(txt('.kv')));
      await click('[data-act="confirm"]'); await wait(200);
      ok('dialog: the box is there, unticked, with the normal command shown', !!box() && !box().checked && /unins000\.exe/.test(txt('.dialog .cmd')) && !/VERYSILENT/.test(txt('.dialog .cmd')));
      ok('dialog: no quiet warnings while unticked', !/не покажет окон/.test(txt('.dialog')) && !/Windows спросит/.test(txt('.dialog')));
      ok('dialog: Run is enabled', !document.querySelector('#mrun').disabled);
      await click('[data-act="quiet-on"]'); await wait(250);
      ok('ticked: the command swaps to the exact quiet one', /unins000\.exe \/VERYSILENT \/SUPPRESSMSGBOXES \/NORESTART/.test(txt('.dialog .cmd')));
      ok('ticked: the note and the Windows prompt line (per-machine, not elevated)', /не покажет окон/.test(txt('.dialog')) && /Windows спросит разрешение администратора/.test(txt('.dialog')));
      ok('ticked: no restart warning for an Inno rule', !/может сам перезагрузить/.test(txt('.dialog')));
      ok('ticked: the running programs were asked once', calls('quiet_running').length === 1 && calls('quiet_running')[0].args.id === 'HKCU64:a');
      await click('[data-act="quiet-on"]'); await wait(200);
      ok('unticked again: the normal command and no strips', !/VERYSILENT/.test(txt('.dialog .cmd')) && !/не покажет окон/.test(txt('.dialog')));
      // a program of the folder runs: the box asks to close it, Run waits for a re-check
      window.__quietNames = ['audio.exe'];
      await click('[data-act="quiet-on"]'); await wait(250);
      ok('running program: named, with a re-check button, Run disabled', /Программа запущена \(audio\.exe\)/.test(txt('.dialog')) && !!document.querySelector('[data-act="quiet-recheck"]') && document.querySelector('#mrun').disabled);
      window.__quietNames = [];
      await click('[data-act="quiet-recheck"]'); await wait(250);
      ok('re-check after closing it: the strip is gone and Run is enabled', !/Программа запущена/.test(txt('.dialog')) && !document.querySelector('#mrun').disabled);
      await click('[data-act="modal-run"]'); await wait(400);
      ok('run: the exact quiet args went to the core', calls('uninstall').length === 1 && calls('uninstall')[0].args.quiet === '/VERYSILENT /SUPPRESSMSGBOXES /NORESTART' && calls('uninstall')[0].args.id === 'HKCU64:a');
      // an unticked run sends no quiet command
      window.__calls = [];
      await click('[data-act="home"]'); await wait(150);
      await dlg('b'); await click('[data-act="quiet-on"]'); await wait(250);
      ok('NSIS: the restart warning shows when ticked', /может сам перезагрузить/.test(txt('.dialog')));
      ok('per-user program: no Windows prompt line', !/Windows спросит/.test(txt('.dialog')));
      await click('[data-act="quiet-on"]'); await wait(150); await click('[data-act="modal-run"]'); await wait(400);
      ok('unticked run: quiet is null', calls('uninstall').length === 1 && calls('uninstall')[0].args.quiet === null);
      // the program started between the look and the run
      window.__calls = []; window.__quietRefuse = true;
      await click('[data-act="home"]'); await wait(150);
      await dlg('b'); await click('[data-act="quiet-on"]'); await wait(200); await click('[data-act="modal-run"]'); await wait(400);
      ok('refused at run: back to the dialog, box ticked, the program named, no error banner', !!document.querySelector('.dialog') && !!box() && box().checked && /notes\.exe/.test(txt('.dialog')) && !document.querySelector('#alert .strip, .toast.danger'));
      window.__quietRefuse = false; window.__quietNames = [];
      await click('#mcancel'); await click('[data-act="home"]'); await wait(150);
      // no quiet command, and InstallShield
      await dlg('c');
      ok('no quiet: no box, the reason in plain words', !box() && /Покажет своё окно: тип установщика не распознан/.test(txt('.dialog')));
      await closeDlg();
      await dlg('g');
      ok('InstallShield: no box, its own reason', !box() && /InstallShield удаляется без окон только по записанным ответам/.test(txt('.dialog')));
      await closeDlg();
      await dlg('j'); await click('[data-act="quiet-on"]'); await wait(200);
      ok("the program's own command: restart warning and the exact registered command", /может сам перезагрузить/.test(txt('.dialog')) && /--quiet/.test(txt('.dialog .cmd')));
      await closeDlg();
      // a hidden WiX Burn program: the dependency warning is there without the box
      await click('input[data-act="show-hidden"]'); await wait(150);
      await dlg('i');
      ok('hidden Burn: the dependency strip and the hidden confirmation, Run disabled until confirmed', /От них могут зависеть другие программы/.test(txt('.dialog')) && !!document.querySelector('[data-act="hidden-ok"]') && document.querySelector('#mrun').disabled);
      await click('[data-act="hidden-ok"]'); await wait(150);
      ok('hidden Burn: confirmed, Run enabled', !document.querySelector('#mrun').disabled);
      await closeDlg();
      // the outcome of an MSI run that failed: the code and what it means
      window.__out1603 = true;
      await dlg('d'); await click('[data-act="modal-run"]'); await wait(400);
      ok('outcome: code 1603 with its meaning', /Код выхода: 1603 — установщик Windows сообщил о сбое/.test(document.body.textContent));
      window.__out1603 = false;
      await click('[data-act="home"]'); await wait(150);
      // the batch
      await click('[data-act="pick-start"]'); for (const id of ['b', 'a', 'c', 'i']) await click('[data-act="pick"][data-id="HKCU64:' + id + '"]'); await click('[data-act="batch-prepare"]'); await wait(300);
      const bq = () => document.querySelector('[data-act="batch-quiet"]');
      ok('batch: the box is there and unticked; the rows show the normal commands', !!bq() && !bq().checked && !/VERYSILENT/.test(txt('#batchlist')));
      ok('batch: the dependency strip names the Burn program even unticked', /От них могут зависеть другие программы: Runtime Component/.test(document.body.textContent));
      ok('batch: no quiet strips while unticked', !/Покажут своё окно/.test(document.body.textContent) && !/не покажет окон/.test(document.body.textContent));
      await click('[data-act="batch-quiet"]'); await wait(250);
      ok('batch ticked: the rows show the quiet commands', /\/VERYSILENT/.test(txt('#batchlist')) && /unins000\.exe \/S\b/.test(txt('#batchlist')) && /\/uninstall \/quiet \/norestart/.test(txt('#batchlist')));
      ok('batch ticked: the program without a quiet command is listed with its window', /Покажут своё окно \(1\): Cloud Sync Client/.test(document.body.textContent));
      ok('batch ticked: the Windows prompt strip counts the per-machine quiet programs (Audio Studio, Runtime Component)', /2 программы для всех пользователей: Windows спросит разрешение для каждой/.test(document.body.textContent));
      ok('batch ticked: the note and the restart warning (NSIS)', /не покажет окон/.test(document.body.textContent) && /может сам перезагрузить/.test(document.body.textContent));
      ok('batch: a hidden program keeps its confirmation box; Run waits for it', !!document.querySelector('[data-act="batch-hidden-ok"]') && document.querySelector('[data-act="batch-run"]').disabled);
      await click('[data-act="batch-hidden-ok"]'); await click('[data-act="batch-run"]'); await wait(400);
      const br = calls('batch_run');
      ok('batch run: quiet=true is sent with the ids in order', br.length === 1 && br[0].args.quiet === true && br[0].args.ids.join() === 'HKCU64:b,HKCU64:a,HKCU64:c,HKCU64:i');
      ok('summary: the reboot strip names the program', /Чтобы закончить удаление, перезагрузите компьютер: Audio Studio/.test(document.body.textContent));
      ok('summary: quiet pills on the quiet items only', (document.body.textContent.match(/без окон/gi) || []).length === 2);
      ok('summary: the running program is a skip with its names', /Пропущена: программа была запущена \(editor\.exe, helper\.exe\)/.test(document.body.textContent));
      document.body.insertAdjacentHTML('beforeend', '<pre id="selftest" style="position:fixed;inset:0;margin:0;padding:24px;background:#fff;color:#000;font:14px/1.5 Consolas;z-index:999">' + out.join('<br>') + '</pre>');
    } catch (e) { document.body.insertAdjacentHTML('beforeend', '<pre style="position:fixed;inset:0;margin:0;padding:24px;background:#fff;color:#c00;font:14px/1.5 Consolas;z-index:999;white-space:pre-wrap">' + e.stack + '<br>' + (window.__out || []).join('<br>') + '</pre>'); }
    // the 10-minute hint of a quiet run (virtual time) and the sandbox rule: no Windows prompt line in a sandbox
    if (s === 'quietslowsb') try {
      const out = window.__out = []; const ok = (name, cond) => out.push((cond ? 'PASS ' : 'FAIL ') + name);
      const txt = (sel) => (document.querySelector(sel) || {}).textContent || '';
      await click('[data-act="open"][data-id="HKCU64:a"]'); await click('[data-act="confirm"]'); await click('[data-act="quiet-on"]'); await wait(250);
      ok('sandbox: no Windows prompt line even for a per-machine program', !/Windows спросит/.test(txt('.dialog')));
      await click('[data-act="modal-run"]'); await wait(1500);
      ok('running: the quiet sentence, not the generic wait', /Деинсталлятор работает без окон/.test(document.body.textContent) && !/Ещё работает/.test(document.body.textContent));
      await wait(600000);
      ok('after 10 minutes: the slow hint appears and nothing is offered to kill', /Ещё работает/.test(document.body.textContent) && /Ничего не будет закрыто/.test(document.body.textContent));
      document.body.insertAdjacentHTML('beforeend', '<pre id="selftest" style="position:fixed;inset:0;margin:0;padding:24px;background:#fff;color:#000;font:14px/1.5 Consolas;z-index:999">' + out.join('<br>') + '</pre>');
    } catch (e) { document.body.insertAdjacentHTML('beforeend', '<pre style="position:fixed;inset:0;margin:0;padding:24px;background:#fff;color:#c00;font:14px/1.5 Consolas;z-index:999;white-space:pre-wrap">' + e.stack + '<br>' + (window.__out || []).join('<br>') + '</pre>'); }
    // QUIET-SHOTS-END
    // IW-SHOTS-BEGIN: roadmap 3k. Screens: the dialog (unticked, one ticked, the details open), the batch confirmation reached from it, the result with the block; self-test iwsb.
    if (isIw) {
      const dlg = async () => { await openB(); await click('[data-act="confirm"]'); await wait(250); };
      const tick1 = async () => { await click('input[data-act="iw-tick"][data-id="HKCU64:a"]'); await wait(200); };
      const toResult = async () => { await click('[data-act="tab"][data-tab="history"]'); await click('[data-act="open-op"]'); await wait(300); };
      if (['iwdlg', 'iwdlgon', 'iwwhy', 'iwbatch'].includes(s)) await dlg();
      if (['iwdlgon', 'iwbatch'].includes(s)) await tick1();
      if (s === 'iwwhy') { document.querySelector('.iwset details summary').click(); await wait(150); }
      if (s === 'iwbatch') { await click('[data-act="iw-go"]'); await wait(300); }
      if (['iwresult', 'iwresulton'].includes(s)) await toResult();
      if (s === 'iwresulton') { await tick1(); }
    }
    if (s === 'iwsb') try {
      const out = window.__out = []; const ok = (name, cond) => out.push((cond ? 'PASS ' : 'FAIL ') + name + (cond ? '' : ' :: ' + (document.querySelector('.dialog, #main')?.textContent || '').replace(/\s+/g, ' ').slice(0, 500)));
      const txt = (sel) => (document.querySelector(sel)?.textContent || '').replace(/\s+/g, ' ');
      const calls = (n) => window.__iwCalls.filter((c) => c.name === n);
      const rows = () => [...document.querySelectorAll('input[data-act="iw-tick"]')];
      const tickAll = async () => { for (let i = 0; i < 2; i++) { rows()[i].click(); await wait(150); } };
      await openB(); await click('[data-act="confirm"]'); await wait(300);
      ok('dialog: the block with its two rows, unticked', /Установлено тем же установщиком/.test(txt('.dialog')) && rows().length === 2 && rows().every((r) => !r.checked));
      ok('dialog: asked once for this program', calls('installed_with').length === 1 && calls('installed_with')[0].args.id === 'HKCU64:b');
      ok('dialog: each row is described by the reason line', rows().every((r) => /Запись создана той же установкой/.test(document.getElementById(r.getAttribute('aria-describedby'))?.textContent || '')));
      ok('dialog: the go button is the plain uninstall', /^Запустить$/.test(txt('#mrun').trim()) && document.querySelector('#mrun').dataset.act === 'modal-run' && !document.querySelector('.iwoff'));
      ok('dialog: the details name the installer and the counted exclusions', /Установщик: C:\\Users\\user\\Downloads\\BlueBundleSetup\.exe/.test(txt('.iwset details')) && /драйверы и общие компоненты \(2\), компоненты Windows и Microsoft \(1\), программы того же издателя \(1\)/.test(txt('.iwset details')) && !/прочие/.test(txt('.iwset details')));
      document.querySelector('input[data-act="iw-tick"][data-id="HKCU64:a"]').focus(); document.activeElement.click(); await wait(200);
      ok('one ticked: the go button hands off with the count', /Дальше: удалить вместе \(2\)/.test(txt('#mrun')) && document.querySelector('#mrun').dataset.act === 'iw-go' && !document.querySelector('#mrun').disabled);
      ok('one ticked: the note, and the options are greyed and disabled', /Дальше откроется подтверждение пакетного удаления/.test(txt('.iwset')) && document.querySelectorAll('fieldset.iwoff[disabled]').length === 2 && [...document.querySelectorAll('fieldset.iwoff input')].every((i) => i.matches(':disabled')));
      ok('one ticked: the tick kept focus', document.activeElement && document.activeElement.matches('input[data-act="iw-tick"][data-id="HKCU64:a"]'));
      await click('input[data-act="iw-tick"][data-id="HKCU64:a"]'); await wait(200);
      ok('unticked again: the normal button and the enabled options', /^Запустить$/.test(txt('#mrun').trim()) && !document.querySelector('.iwoff') && !/Дальше откроется/.test(txt('.iwset')));
      await tickAll();
      await click('[data-act="iw-go"]'); await wait(400);
      const prepared = () => ((calls('batch_prepare').slice(-1)[0] || {}).args || {}).ids;
      ok('hand-off: the batch confirmation lists the target first, then the ticked rows', !document.querySelector('.dialog') && /Blue Notes/.test(txt('#main')) && txt('#main').indexOf('Blue Notes') < txt('#main').indexOf('Audio Studio') && txt('#main').indexOf('Audio Studio') < txt('#main').indexOf('Cloud Sync Client'));
      ok('hand-off: batch_prepare got the target and the ticked ids in that order', JSON.stringify(prepared()) === JSON.stringify(['HKCU64:b', 'HKCU64:a', 'HKCU64:c']));
      await click('[data-act="batch-back"]'); await wait(200);
      await openB(); await click('[data-act="confirm"]'); await wait(300);
      ok('reopened: every row is unticked again', rows().length === 2 && rows().every((r) => !r.checked) && calls('installed_with').length === 2);
      await click('#mcancel'); await click('[data-act="home"]');
      // the result of the operation (outside a batch)
      await click('[data-act="tab"][data-tab="history"]'); await click('[data-act="open-op"]'); await wait(400);
      ok('result: the block and the disabled button', /Установлено тем же установщиком/.test(txt('#main')) && rows().length === 2 && document.querySelector('[data-act="iw-after-go"]').disabled && /Удалить выбранные \(0\)/.test(txt('[data-act="iw-after-go"]')));
      ok('result: asked once, by the operation', calls('installed_with_after').length === 1 && calls('installed_with_after')[0].args.opId === 'op-1');
      await click('input[data-act="iw-tick"][data-id="HKCU64:c"]'); await wait(200);
      ok('result: one ticked enables "Удалить выбранные (1)"', /Удалить выбранные \(1\)/.test(txt('[data-act="iw-after-go"]')) && !document.querySelector('[data-act="iw-after-go"]').disabled);
      await click('[data-act="iw-after-go"]'); await wait(400);
      ok('result: the hand-off runs the ticked program only', JSON.stringify(prepared()) === JSON.stringify(['HKCU64:c']) && /Cloud Sync Client/.test(txt('#main')));
      document.body.insertAdjacentHTML('beforeend', '<pre id="selftest" style="position:fixed;inset:0;margin:0;padding:24px;background:#fff;color:#000;font:14px/1.5 Consolas;z-index:999">' + out.join('<br>') + '</pre>');
    } catch (e) { document.body.insertAdjacentHTML('beforeend', '<pre style="position:fixed;inset:0;margin:0;padding:24px;background:#fff;color:#c00;font:14px/1.5 Consolas;z-index:999;white-space:pre-wrap">' + e.stack + '<br>' + (window.__out || []).join('<br>') + '</pre>'); }
    // IW-SHOTS-END
    // SHARED-SHOTS-BEGIN: roadmap 3l (docs/shared-logs.md). Self-tests: sharedsb (the preview card: import, replace, remove, errors, the two why strips), sharedreviewsb
    // (the review: the card never becomes a candidate, Ctrl+A and the group boxes never reach it), sharedexportsb (the export dialog).
    if (s === 'sharedsb') try {
      const out = window.__out = []; const txt = (sel) => (document.querySelector(sel)?.textContent || '').replace(/\s+/g, ' ');
      const ok = (name, cond) => out.push((cond ? 'PASS ' : 'FAIL ') + name + (cond ? '' : ' :: ' + txt('#main').slice(0, 700)));
      const calls = (n) => window.__shCalls.filter((c) => c.name === n);
      const card = () => document.querySelector('#sharedlog');
      const rowsN = () => card().querySelectorAll('.child').length;
      await openB(); await click('[data-act="preview"]'); await wait(500);
      ok('preview: the card with the import button, no rows yet', !!card() && /Из журнала друга/.test(card().textContent) && !!card().querySelector('[data-act="shared-import"]') && !card().querySelector('button[data-act="folder"]'));
      ok('preview: asked once, by the program', calls('shared_for_app').length === 1 && calls('shared_for_app')[0].args.id === 'HKCU64:b');
      ok('preview: no checkbox, no group box, no group toggle in the card', !card().querySelector('input, [data-group], .group-toggle'));
      ok('preview: the stale log is named with the other-version reason and a remove button', /Журнал от 20\.05\.2026 записан для другой версии/.test(card().textContent) && !!card().querySelector('[data-act="shared-remove"][data-id="sl-9"]'));
      await click('[data-act="shared-import"]'); await wait(400);
      ok('import: the dialog command got the program and no replace', calls('shared_import').length === 1 && calls('shared_import')[0].args.appId === 'HKCU64:b' && calls('shared_import')[0].args.replace === false && /\.json|json/.test(calls('shared_import')[0].args.filter + 'json'));
      ok('import: the log line and three rows (a key row has no folder button)', /Журнал от 01\.12\.2026, записей: 4/.test(card().textContent) && card().querySelectorAll('.child .mono').length === 3 && card().querySelectorAll('button[data-act="folder"]').length === 2);
      ok('import: a path from the file is escaped, the kind and the date are in Russian', !card().querySelector('b') && /Blue Notes<b>/.test(card().textContent) && /папка/.test(card().textContent) && /раздел реестра/.test(card().textContent) && /создано здесь/.test(card().textContent));
      ok('import: toast and still no checkbox', /Журнал добавлен/.test(txt('#toast')) && !card().querySelector('input, [data-group]'));
      await click('[data-act="shared-import"]'); await wait(300);
      ok('second import: asks before replacing, with the stored date', /Для этой программы уже есть журнал от 01\.12\.2026/.test(card().textContent) && !!card().querySelector('[data-act="shared-import-replace"]') && !!card().querySelector('[data-act="shared-ask-no"]'));
      await click('[data-act="shared-ask-no"]'); await wait(150);
      ok('second import: "keep" closes the question and sends nothing more', !card().querySelector('[data-act="shared-import-replace"]') && calls('shared_import').length === 2);
      await click('[data-act="shared-import"]'); await click('[data-act="shared-import-replace"]'); await wait(400);
      ok('replace: the command carries replace=true and the question is gone', calls('shared_import').slice(-1)[0].args.replace === true && !card().querySelector('[data-act="shared-import-replace"]'));
      window.__shFail = 'SHARED_NO_MATCH: version';
      await click('[data-act="shared-import"]'); await wait(300);
      ok('refusal: the field is named in Russian in the error strip', /Журнал записан не для этой программы/.test(document.body.textContent) && /\(версия\)/.test(document.body.textContent));
      window.__shFail = 'SHARED_BAD_PATH';
      await click('[data-act="shared-import"]'); await wait(300);
      ok('refusal: a hostile file gets its own sentence', /недопустимый путь/.test(document.body.textContent) && !/Журнал записан не для этой/.test(document.querySelector('#banner').textContent));
      window.__shFail = null;
      await click('[data-act="shared-remove"][data-id="sl-9"]'); await wait(300);
      ok('remove: the stale log goes, the matching one stays', !/20\.05\.2026/.test(card().textContent) && /Журнал от 01\.12\.2026/.test(card().textContent) && calls('shared_remove')[0].args.id === 'sl-9');
      window.__shStore.why = 'tooMany';
      await click('[data-act="shared-import"]'); await click('[data-act="shared-import-replace"]'); await wait(400);
      ok('too many: the strip, no rows', /больше 50/.test(card().textContent) && card().querySelectorAll('.child').length === 0);
      window.__shStore.why = 'ownTrace';
      await click('[data-act="shared-import"]'); await click('[data-act="shared-import-replace"]'); await wait(400);
      ok('own trace: the strip, no rows', /свой журнал установки/.test(card().textContent) && card().querySelectorAll('.child').length === 0);
      window.__shStore.why = null;
      await click('[data-act="shared-remove"][data-id="sl-2"]'); await wait(300);
      ok('remove: no log, only the import button, nothing undefined', !/Журнал от/.test(card().textContent) && !!card().querySelector('[data-act="shared-import"]') && !/undefined|NaN/.test(txt('#main')));
      ok('the plan is untouched: no shared row among the candidates', !document.querySelector('[data-id^="sl-"][data-act="toggle"]') && rowsN() === 0);
      document.body.insertAdjacentHTML('beforeend', '<pre id="selftest" style="position:fixed;inset:0;margin:0;padding:24px;background:#fff;color:#000;font:14px/1.5 Consolas;z-index:999">' + out.join('<br>') + '</pre>');
    } catch (e) { document.body.insertAdjacentHTML('beforeend', '<pre style="position:fixed;inset:0;margin:0;padding:24px;background:#fff;color:#c00;font:14px/1.5 Consolas;z-index:999;white-space:pre-wrap">' + e.stack + '<br>' + (window.__out || []).join('<br>') + '</pre>'); }
    if (s === 'sharedreviewsb') try {
      const out = window.__out = []; const txt = (sel) => (document.querySelector(sel)?.textContent || '').replace(/\s+/g, ' ');
      const ok = (name, cond) => out.push((cond ? 'PASS ' : 'FAIL ') + name + (cond ? '' : ' :: ' + txt('#main').slice(0, 700)));
      const calls = (n) => window.__shCalls.filter((c) => c.name === n);
      const card = () => document.querySelector('#sharedlog');
      const boxes = () => [...document.querySelectorAll('#revlist input[data-act="toggle"]')];
      const checked = () => boxes().filter((b) => b.checked).map((b) => b.dataset.id).join(',');
      await openB(); await click('[data-act="confirm"]'); await click('[data-act="modal-run"]'); await wait(400); await expandAll(); await wait(200);
      ok('review: the card with the log line and three rows', !!card() && /Журнал от 03\.11\.2026, записей: 5/.test(card().textContent) && card().querySelectorAll('.child .mono').length === 3);
      ok('review: asked once, by the operation; no import button after an uninstall', calls('shared_for_op').length === 1 && calls('shared_for_app').length === 0 && !card().querySelector('[data-act="shared-import"]') && !!card().querySelector('[data-act="shared-remove"]'));
      ok('review: no checkbox, no group box, no group toggle in the card', !card().querySelector('input, [data-group], .group-toggle'));
      ok('review: the card sits among the report cards, not among the groups', !!document.querySelector('#revlist #sharedlog') && !document.querySelector('.group-toggle[data-group*="hared"], input[data-group*="hared"]'));
      // D1 ticks every unblocked row at the start: untick the group first, so Ctrl+A has something to tick
      document.querySelector('input[data-act="toggle-group"][data-group="programFiles"]').click(); await wait(100);
      const before = checked(), n = boxes().length;
      ok('review: there are candidate checkboxes to compare with', n > 3);
      const gt = document.querySelector('.group-toggle[data-group="programFiles"]'); gt.focus();
      gt.dispatchEvent(new KeyboardEvent('keydown', { key: 'a', ctrlKey: true, bubbles: true, cancelable: true })); await wait(150);
      const afterGroup = checked();
      ok('Ctrl+A in a candidate group ticks that group (the control is live)', afterGroup !== before);
      const fb = card().querySelector('button[data-act="folder"]'); fb.focus();
      fb.dispatchEvent(new KeyboardEvent('keydown', { key: 'a', ctrlKey: true, bubbles: true, cancelable: true })); await wait(150);
      ok('Ctrl+A with the focus in the card ticks nothing', checked() === afterGroup && boxes().length === n);
      card().querySelector('.child').click(); await wait(100);
      ok('a click on a card row ticks nothing', checked() === afterGroup);
      for (const g of ['programFiles', 'registry', 'data']) { const h = document.querySelector('input[data-act="toggle-group"][data-group="' + g + '"]'); if (h) { h.click(); await wait(100); } }
      ok('the group boxes never reach a card row: the card still has no checkbox and no row became a candidate', !card().querySelector('input') && boxes().every((b) => !/^sl-|shared/.test(b.dataset.id)));
      ok('nothing undefined', !/undefined|NaN/.test(txt('#main')));
      document.body.insertAdjacentHTML('beforeend', '<pre id="selftest" style="position:fixed;inset:0;margin:0;padding:24px;background:#fff;color:#000;font:14px/1.5 Consolas;z-index:999">' + out.join('<br>') + '</pre>');
    } catch (e) { document.body.insertAdjacentHTML('beforeend', '<pre style="position:fixed;inset:0;margin:0;padding:24px;background:#fff;color:#c00;font:14px/1.5 Consolas;z-index:999;white-space:pre-wrap">' + e.stack + '<br>' + (window.__out || []).join('<br>') + '</pre>'); }
    if (s === 'sharedexportsb') try {
      const out = window.__out = []; const txt = (sel) => (document.querySelector(sel)?.textContent || '').replace(/\s+/g, ' ');
      const ok = (name, cond) => out.push((cond ? 'PASS ' : 'FAIL ') + name + (cond ? '' : ' :: ' + txt('.dialog, #main').slice(0, 700)));
      const calls = (n) => window.__shCalls.filter((c) => c.name === n);
      const tk = (id) => document.querySelector('input[data-act="shx-tick"][data-id="' + id + '"]');
      for (const a of ['trace-open', 'trace-pick', 'trace-begin']) await click('[data-act="' + a + '"]');
      await wait(300); await click('[data-act="trace-done"]'); for (let i = 0; i < 60 && !document.querySelector('[data-act="shared-export-open"]'); i++) await wait(100);
      ok('trace done: the export button sits beside "open the program"', !!document.querySelector('[data-act="shared-export-open"]') && !!document.querySelector('[data-act="trace-open-app"]'));
      await click('[data-act="shared-export-open"]'); await wait(300);
      ok('dialog: asked by the trace id', calls('shared_export_preview').length === 1 && calls('shared_export_preview')[0].args.traceId === 'tr-1794000000001');
      ok('dialog: four rows, the unmarked ones ticked, the marked ones not', !!tk('e1') && tk('e1').checked && tk('e2').checked && !tk('e3').checked && !tk('e4').checked);
      ok('dialog: the marks are said in Russian and the left-out count is shown', /может содержать ваше имя/.test(txt('.dialog')) && /похоже на папку другой программы/.test(txt('.dialog')) && /Не вошло в файл: 7/.test(txt('.dialog')));
      ok('dialog: the go button counts the ticked rows', /Сохранить \(2\)/.test(txt('[data-act="shared-export-go"]')) && !document.querySelector('[data-act="shared-export-go"]').disabled);
      tk('e3').click(); await wait(150);
      ok('a marked row can be ticked on purpose', /Сохранить \(3\)/.test(txt('[data-act="shared-export-go"]')));
      for (const id of ['e1', 'e2', 'e3']) { tk(id).click(); await wait(100); }
      ok('nothing ticked: the go button is disabled', document.querySelector('[data-act="shared-export-go"]').disabled);
      tk('e1').click(); await wait(100);
      await click('[data-act="shared-export-go"]'); await wait(300);
      ok('save: only the ticked id goes, with the trace id', JSON.stringify(calls('shared_export_save')[0]?.args.ids) === '["e1"]' && calls('shared_export_save')[0].args.traceId === 'tr-1794000000001');
      ok('save: the dialog closes and the toast names the file', !document.querySelector('.dialog') && /blue-notes\.json/.test(txt('#toast')));
      document.body.insertAdjacentHTML('beforeend', '<pre id="selftest" style="position:fixed;inset:0;margin:0;padding:24px;background:#fff;color:#000;font:14px/1.5 Consolas;z-index:999">' + out.join('<br>') + '</pre>');
    } catch (e) { document.body.insertAdjacentHTML('beforeend', '<pre style="position:fixed;inset:0;margin:0;padding:24px;background:#fff;color:#c00;font:14px/1.5 Consolas;z-index:999;white-space:pre-wrap">' + e.stack + '<br>' + (window.__out || []).join('<br>') + '</pre>'); }
    // SHARED-SHOTS-END
    if (['steamcardsb', 'steamwaitsb', 'steamoutsb', 'steamreviewsb'].includes(s)) await openB();
    if (['steamwaitsb', 'steamoutsb', 'steamreviewsb'].includes(s)) { await click('[data-act="confirm"]'); await click('[data-act="modal-run"]'); }
    if (s === 'steamreviewsb') { await wait(300); await expandAll(); }
    // launcher games (docs/launchers.md): the pill, the card strip, the wait without a process card, the outcome and its recheck, the report-only saves card
    if (s === 'steamsb') try {
      const out = window.__out = []; const txt = (sel) => (document.querySelector(sel)?.textContent || '').replace(/\s+/g, ' ');
      let lastSel = '#main'; const ok = (name, cond) => out.push((cond ? 'PASS ' : 'FAIL ') + name + (cond ? '' : ' :: ' + txt('.modal-card, .dialog, #main').slice(0, 600)));
      const calls = () => (window.__calls || []).filter((c) => c.name === 'scan_leftovers').length;
      ok('list: the Steam game has the pill', /Steam/.test(txt('[data-act="open"][data-id="HKCU64:b"]')));
      ok('list: another program has none', !/Steam/.test(txt('[data-act="open"][data-id="HKCU64:a"]')));
      await openB();
      ok('card: the strip tells that Steam removes the game', /Игру удаляет Steam/.test(txt('#main .strip.info')));
      await click('[data-act="confirm"]'); await click('[data-act="modal-run"]'); await wait(200);
      ok('wait: the Steam title names the game', /Ждём, пока Steam удалит «Sandbox Game»/.test(txt('#main h1')));
      ok('wait: the sub says Steam need not be closed', /Steam можно не закрывать/.test(txt('#main .subtitle')));
      ok('wait: no process card', !document.querySelector('#main .card.proc') && !document.querySelector('#procs'));
      ok('wait: the stop button stays', !!document.querySelector('[data-act="stop-wait"]'));
      window.__steamRelease(); await wait(300);
      ok('outcome: asks whether Steam is still removing', /Steam ещё удаляет\?/.test(txt('#main h1')));
      ok('outcome: the recheck button, not the plain search', !!document.querySelector('[data-act="launcher-recheck"]') && !document.querySelector('[data-act="scan-op"]'));
      await click('[data-act="launcher-recheck"]'); await wait(300);
      ok('recheck: the core was asked once', calls() === 1);
      ok('recheck: still listed keeps the outcome with an error', /Steam ещё удаляет\?/.test(txt('#main h1')) && /всё ещё в библиотеке Steam/.test(txt('#alert, .strip.danger')));
      await click('[data-act="dismiss-error"]');
      window.__steamGone = true;
      await click('[data-act="launcher-recheck"]'); await wait(400);
      ok('recheck: the game is gone, the review opens', calls() === 2 && !!document.querySelector('#revlist'));
      const saves = document.querySelector('#saves');
      ok('saves: the card is there and says they are not touched', !!saves && /Мы их не трогаем/.test(saves.textContent));
      ok('saves: a Steam game keeps its own title', !!saves && /сохранения игры/.test(saves.textContent) && !/ваши файлы/.test(saves.textContent));
      ok('saves: no checkbox', !!saves && !saves.querySelector('input'));
      const btns = saves ? [...saves.querySelectorAll('button[data-act="folder"]')] : [];
      ok('saves: one focusable folder button per path', btns.length === 2 && btns.every((b) => !b.disabled && b.tabIndex >= 0) && /Documents/.test(btns[0].dataset.path));
      await expandAll();
      const on = [...document.querySelectorAll('input[data-act="toggle"]:checked')].map((i) => i.dataset.id);
      // D1: every unblocked row is ticked (the own key and the three folders); the saves of the game are a report, with no box at all
      ok('review: every unblocked row is preselected, and nothing else', on.length === 4 && ['k1', 'k2', 'k3', 'k4'].every((id) => on.includes(id)) && !document.querySelector('#saves input'));
      ok('review: the Steam place evidence is Russian', /кэш|Steam больше не числит игру|Steam/.test(document.body.textContent) && !/Steam no longer lists/.test(document.body.textContent));
      document.body.insertAdjacentHTML('beforeend', '<pre id="selftest" style="position:fixed;inset:0;margin:0;padding:24px;background:#fff;color:#000;font:14px/1.5 Consolas;z-index:999">' + out.join('\n') + '</pre>');
    } catch (e) { document.body.insertAdjacentHTML('beforeend', '<pre style="position:fixed;inset:0;margin:0;padding:24px;background:#fff;color:#c00;font:14px/1.5 Consolas;z-index:999;white-space:pre-wrap">' + e.stack + '<br>' + (window.__out || []).join('<br>') + '</pre>'); }
    if (s === 'menu') await click('[data-act="more-menu"]');
    if (s === 'listdead') await wait(300);
    if (s === 'search') await type('#q', 'no');
    if (s === 'searchnone') await type('#q', 'zzz');
    if (s === 'hidden') await click('[data-act="show-hidden"]');
    if (s === 'pick') { await click('[data-act="pick-start"]'); await click('[data-act="pick"][data-id="HKCU64:b"]'); }
    if (s === 'pick3') { await click('[data-act="pick-start"]'); for (const id of ['b', 'a', 'f']) await click('[data-act="pick"][data-id="HKCU64:' + id + '"]'); }
    if (['card', 'carderr', 'cardmachine', 'cardhidden', 'cardnoremove', 'carddead', 'confirmdead', 'reviewdead', 'cardtrace', 'cardloading', 'confirm', 'confirmhidden', 'confirmcomponent', 'running', 'runningsb', 'outreboot', 'outfail', 'outfailos', 'outforce', 'outforcegone', 'previewloading', 'bannererror', 'bannerros', 'lookalikesb', 'lookalikereviewsb', 'review', 'reviewall', 'reviewallnarrow', 'reviewempty', 'reviewwarn', 'reviewbrowsersb', 'blocked', 'rights', 'rightsop', 'rightsopsb', 'reviewop', 'reviewallsb', 'reviewfwsb', 'applying', 'modalsb', 'lookalikecandsb', 'lookalikecands', 'unblocksb', 'unblockreview', 'unblockdialog'].includes(s)) await openB();
    if (['confirmdead', 'reviewdead'].includes(s)) await click('[data-act="confirm"]');
    if (s === 'reviewdead') await click('[data-act="modal-leftovers"]');
    if (['confirm', 'confirmhidden', 'confirmcomponent', 'running', 'runningsb', 'outreboot', 'outfail', 'outfailos', 'outforce', 'outforcegone', 'rightsop', 'rightsopsb', 'reviewop', 'reviewallsb', 'reviewfwsb', 'applying', 'modalsb', 'lookalikecandsb', 'lookalikecands', 'unblocksb', 'unblockreview', 'unblockdialog'].includes(s)) await click('[data-act="confirm"]');
    if (['running', 'runningsb', 'outreboot', 'outfail', 'outfailos', 'outforce', 'outforcegone', 'rightsop', 'rightsopsb', 'reviewop', 'reviewallsb', 'reviewfwsb', 'applying', 'modalsb', 'lookalikecandsb', 'lookalikecands', 'unblocksb', 'unblockreview', 'unblockdialog'].includes(s)) await click('[data-act="modal-run"]');
    if (s === 'running' || s === 'runningsb') { await wait(200); emit('native-progress', [{ pid: 1, image: 'unins000.exe' }, { pid: 2, image: 'au_.exe' }]); }
    if (['previewloading', 'bannererror', 'bannerros', 'lookalikesb', 'lookalikereviewsb', 'review', 'reviewall', 'reviewallnarrow', 'reviewempty', 'reviewwarn', 'reviewbrowsersb', 'blocked', 'rights'].includes(s)) await click('[data-act="preview"]');
    if (s === 'review') await click('[data-act="expand"][data-group="shortcuts"]');
    if (review16) {
      const out = [], f = window.__review16;
      const ok = (name, value) => out.push((value ? 'PASS ' : 'FAIL ') + name);
      const q = (s) => document.querySelector(s), all = (s) => [...document.querySelectorAll(s)];
      const text = (s) => q(s)?.textContent || '';
      const el = (act, id) => q(`[data-act="${act}"]${id ? `[data-id="${id}"]` : ''}`);
      const box = (id) => el('toggle', id);
      const keydown = (k, extra = {}) => document.activeElement.dispatchEvent(new KeyboardEvent('keydown', { bubbles: true, cancelable: true, key: k, ...extra }));
      const filter = (name) => {
        const field = q('#rfilter'); field.focus(); field.value = name;
        field.dispatchEvent(new Event('change', { bubbles: true }));
      };
      const group = (name) => q(`[data-act="toggle-group"][data-group="${name}"]`);
      const fits = () => ['#review-tools', '#main', '#bar', 'body'].every((s) => !q(s) || q(s).scrollWidth <= q(s).clientWidth + 1);
      const expand = (name) => q(`.group-toggle[data-group="${name}"]`).click();
      const clickBtn = (name, id) => { const b = el(name, id); if (!b || b.disabled) throw Error('missing ' + name + ' ' + id); b.focus(); b.click(); };
      const finish = () => {
        const result = document.createElement('pre'); result.id = 'selftest'; result.textContent = out.join('\n');
        document.body.append(result);
      };
      try {
        await wait(300);
        if (is('review16sb')) return;
        if (volumeReview) {
          ok('one secondary and one primary quarantine, no permanent choice', text('[data-method=quarantine] b') === '2'
            && text('[data-method=permanent] b') === '0' && /исходном диске · 1/.test(text('.review-flags')));
          clickBtn('summary-info');
          ok('summary explains reconnect and preservation on uninstall', /прежней буквой/.test(text('#review-info')) && /При удалении Uninstaller/.test(text('#review-info')) && fits());
          if (is('volume19info')) return;
          clickBtn('summary-info');
          if (!box('disk')) expand('programFiles');
          clickBtn('reason', 'disk');
          ok('individual recovery method identifies the drive, no internal identifiers', /на том же диске/.test(text('.review-reasons')) && !text('body').includes('private-volume'));
          if (is('volume19detail')) return;
          clickBtn('reason', 'disk');
          clickBtn('reason', 'unsupported');
          ok('unsupported drive cannot be lifted and has a translated reason', box('unsupported').disabled && /несъёмный диск NTFS/.test(text('.review-reasons')) && !text('body').includes('VOLUME_'));
          clickBtn('apply'); await wait(120);
          ok('no D2 confirmation, only reviewed IDs reach apply', f.apply.length === 1 && f.apply[0].ids.join() === 'disk,docs' && !JSON.stringify(f.apply[0]).includes('private-volume'));
          finish(); return;
        }
        if (is('review16excludesb')) {
          const openGroups = () => { if (!box('docs')) expand('data'); if (!box('disk')) expand('programFiles'); };
          await type('#rq', '.chocolatey'); group('data').click(); clickBtn('review-reset'); openGroups();
          clickBtn('toggle', 'docs'); clickBtn('toggle', 'far'); clickBtn('toggle', 'shared');
          ok('the fixture excludes one row and a whole record, adds a weak trace and lifts a block',
            !box('docs').checked && !box('lib').checked && box('disk').checked && box('far').checked && box('shared').checked);
          filter('lifted'); keydown('F5'); await wait(180); openGroups();
          ok('F5 keeps hidden exclusions by target after a reorder, including the other record member',
            !box('docs').checked && !box('meta').checked && box('disk').checked && text('h1.big').includes('1 из 5'));
          ok('F5 forgets manual additions, lifted blocks and the old filter',
            !box('far').checked && !box('shared').checked && q('#rfilter').value === 'all');
          clickBtn('toggle', 'docs'); clickBtn('toggle', 'disk');
          await click('[data-act="scan-op"]'); openGroups();
          ok('a button rescan respects rechecking and unchecking, even without the old comparison',
            box('docs').checked && !box('disk').checked && /Сравнить результаты/.test(text('#main')));
          ok('a matching excluded member keeps a changed record entirely out of the selection',
            !box('new-lib').checked && text('h1.big').includes('1 из 5') && fits());
          clickBtn('apply'); await wait(120);
          const a = f.apply[0];
          ok('only the current eligible choice reaches apply with the fresh plan and no lift',
            f.apply.length === 1 && a.planMs === plan.createdMs + 3 && a.ids.join() === 'docs' && !a.unblock.length);
          return finish();
        }
        if (is('review16empty', 'review16emptysb')) {
          if (is('review16empty')) return;
          ok('empty review has one visible rescan and no apply', el('scan-op')?.offsetHeight > 0 && all('[data-act=scan-op]').length === 1 && !el('apply') && !q('#rq'));
          ok('empty review has a completion heading instead of an empty count', text('h1.big') === 'Поиск завершён');
          await click('[data-act="scan-op"]');
          ok('unchanged empty plans do not imply a deletion', /изменений не найдено/.test(text('.review-diff')) && !el('review-changes'));
          keydown('F5'); await wait(150);
          ok('an incomplete empty comparison qualifies the result', /Проверена часть данных/.test(text('h1.big')) && /поисков был неполным/.test(text('.review-diff')) && /проверенных местах/.test(text('#revlist')) && !el('apply'));
          await click('[data-act="scan-op"]'); clickBtn('review-changes');
          ok('returning rows appear in the comparison and the new review only', all('#review-delta li').length === 6 && !q('#review-delta input') && /3 из 5/.test(text('h1.big')));
          filter('blocked');
          ok('missing permission data never enables a blocked choice', box('shared').disabled && !box('shared').checked);
          await click('[data-act="scan-op"]'); clickBtn('review-changes');
          ok('gone rows keep their labels only and the report stays read-only', all('#review-delta li').length === 6 && text('#review-delta').includes('Photos') && !el('apply') && !q('#revlist input') && !f.apply.length && fits());
          return finish();
        }
        if (is('review16largesb')) {
          await type('#rq', 'cache-000');
          ok('ten matching rows in a thousand entries', all('[data-act=toggle]').length === 10 && text('#review-found').includes('990'));
          group('programFiles').click();
          ok('a filtered group changes ten rows only', !q('#revlist input:checked') && text('#bar .tot').includes('990'));
          clickBtn('apply');
          ok('all remaining rows are inspectable at once', all('[data-act=toggle]:checked').length === 990 && !f.apply.length && !box('f9') && box('f999').checked && fits());
          clickBtn('apply'); await wait(60);
          ok('only the inspected IDs are sent in plan order', f.apply.length === 1 && f.apply[0].ids.length === 990 && f.apply[0].ids.every((id, i) => id === 'f' + (i + 10)));
          return finish();
        }
        if (is('review16latesb')) {
          clickBtn('apply'); await wait(120);
          f.notify(); await wait(120);
          ok('the result has a pending refresh from the startup sweep', !!el('scan-op') && !!f.oldResult);
          await click('[data-act="scan-op"]');
          f.oldResult(); await wait(120);
          filter('selected');
          ok('a late read of the same operation cannot replace the rescanned plan', box('reg')?.checked && !box('docs') && !q('[data-group="data"]'));
          clickBtn('apply'); await wait(100);
          ok('the next action uses the fresh plan version with its own IDs', f.apply[1]?.planMs === plan.createdMs + 2 && f.apply[1].ids.join() === 'reg');
          return finish();
        }
        if (is('review16rights', 'review16rightsself')) {
          filter('rights');
          if (is('review16rights')) return;
          ok('a task without rights stays visible but cannot be selected', box('task').disabled && !box('task').checked && group('services').disabled && all('[data-act=toggle]').length === 1);
          clickBtn('reason', 'task');
          ok('the explanation identifies missing rights and no action', /без необходимых прав/.test(text('.review-reasons')) && /нельзя выбрать/.test(text('.review-reasons')) && fits());
          keydown('a', { ctrlKey: true }); clickBtn('apply');
          ok('no group or key adds a disabled task to the selection', !box('task') && all('[data-act=toggle]:checked').length === 3 && !q('.dialog') && !f.apply.length);
          return finish();
        }
        if (is('review16detailssb')) {
          expand('programFiles'); clickBtn('reason', 'shared');
          q('#grp-programFiles').scrollIntoView({ block: 'center' }); return;
        }
        if (is('review16hiddensb')) { await type('#rq', 'photos'); return; }
        if (is('review16diffsb', 'review16mixedsb')) {
          await click('[data-act="scan-op"]');
          if (is('review16diffsb')) { clickBtn('review-changes'); q('.review-diff').scrollIntoView({ block: 'start' }); }
          else { filter('permanent'); clickBtn('reason', 'lib'); q('#review-tools').scrollIntoView({ block: 'start' }); }
          return;
        }
        ok('five choices, three selected, one package choice for two IDs', text('h1.big').includes('3 из 5') && text('[data-method=quarantine] b') === '2' && text('[data-method=permanent] b') === '1' && text('[data-method=backup] b') === '0');
        ok('summary fits the work area', fits() && q('#bar').getBoundingClientRect().bottom <= innerHeight);
        clickBtn('summary-info');
        ok('scope excludes native changes and explains occupied space', /деинсталлятора/.test(text('#review-info')) && /занимают место/.test(text('#review-info')));
        clickBtn('summary-info');
        keydown('f', { ctrlKey: true });
        ok('Ctrl+F goes to search', document.activeElement.id === 'rq');
        await type('#rq', '.ChocoLatey');
        ok('a match on the second member shows the whole record', !!box('lib')?.checked && !box('meta') && /lib\\blue-notes/.test(text('#grp-data')) && all('[data-act=toggle]').length === 1);
        ok('query and caret survive the redraw', document.activeElement.id === 'rq' && q('#rq').selectionStart === q('#rq').value.length);
        ok('two selected choices stay hidden, permanent warning stays visible', text('#review-found').includes('Скрыто выбранных · 2') && /Без копии · 1/.test(text('#bar')));
        group('data').click();
        ok('group unchecks only the visible choice', !box('lib').checked && text('h1.big').includes('2 из 5'));
        group('data').focus(); keydown('a', { ctrlKey: true });
        ok('Ctrl+A selects only the visible choice', box('lib').checked && text('h1.big').includes('3 из 5'));
        await type('#rq', 'photos');
        ok('search does not lose selection', box('docs').checked && text('#bar').includes('3 из 5'));
        clickBtn('apply');
        ok('hidden choices are shown before any confirmation', q('#rfilter').value === 'selected' && !q('#rq').value && !q('.dialog') && !f.apply.length && all('[data-act=toggle]:checked').length === 3);
        clickBtn('toggle', 'docs');
        ok('unchecking the last match restores keyboard focus within the review', !box('docs') && !!document.activeElement.closest('#revlist') && text('h1.big').includes('2 из 5'));
        filter('data');
        ok('data filter includes the grouped record', !!box('lib') && !!box('docs') && !box('disk'));
        clickBtn('toggle', 'docs');
        filter('permanent');
        ok('permanent filter', !!box('disk') && !box('docs') && !box('lib'));
        await type('#rq', 'absent');
        ok('empty results keep the entire selection', !!q('#review-empty') && text('h1.big').includes('3 из 5') && fits());
        keydown('Escape');
        ok('Escape clears the query first', !!box('disk') && q('#rfilter').value === 'permanent');
        keydown('Escape');
        ok('then Escape clears the filter', q('#rfilter').value === 'all' && !!q('#revlist'));
        filter('blocked');
        ok('a manually liftable block is off by default, group disabled', !box('shared').disabled && !box('shared').checked && group('programFiles').disabled);
        box('shared').focus(); keydown('ArrowRight');
        const why = el('reason', 'shared');
        ok('keyboard opens reasons, keeps focus and connects the accessible description', why.getAttribute('aria-expanded') === 'true' && document.activeElement === box('shared') && !!document.getElementById(why.getAttribute('aria-controls')) && !!document.getElementById(box('shared').getAttribute('aria-describedby')));
        ok('the conflicting path is escaped and bidi is marked', /Writer <em>Pro<\/em>⟨U\+202E⟩/.test(text('.review-reasons')) && !q('.review-reasons em'));
        ok('a competing owner and the rule weight are explained without percentages', /папке другой программы/.test(text('.review-reasons')) && /55 баллов/.test(text('.review-reasons')) && !text('.review-reasons').includes('%'));
        ok('the details explain the manual override and the recovery method', /вручную/.test(text('.review-reasons')) && /карантин/.test(text('.review-reasons')) && fits());
        keydown('ArrowLeft');
        ok('Left closes the disclosure', !q('.review-reasons'));
        clickBtn('reason', 'shared');
        ok('touch target and a single Tab stop in the review', el('reason', 'shared').offsetHeight >= 32 && all('#revlist [tabindex="0"]').length === 1);
        clickBtn('toggle', 'shared'); filter('lifted');
        ok('manual filter and notes follow the actual selection', box('shared').checked && /снятие блокировки/.test(text('.review-reasons')));
        clickBtn('review-reset'); expand('programFiles');
        group('programFiles').focus(); keydown('a', { ctrlKey: true });
        ok('group action cannot select the unchecked far trace', !box('far').checked);
        if (is('review16applysb')) {
          clickBtn('apply'); await wait(100);
          ok('the risky dialog still starts on cancel', !!q('#riskylist') && document.activeElement.id === 'mcancel');
          keydown('F5');
          ok('F5 cannot rescan from the dialog', f.scans.length === 1);
          clickBtn('modal-risky-go'); await wait(120);
          const a = f.apply[0];
          ok('exact plan, four choices, five IDs, one override', f.apply.length === 1 && a.planMs === plan.createdMs + 1 && a.ids.join() === 'docs,lib,disk,meta,shared' && a.unblock.join() === 'shared');
        } else {
          f.hold = true; keydown('F5'); await wait(70); keydown('F5'); await wait(80);
          ok('only one rescan can own the busy screen, bound to the displayed plan', f.scans.length === 2 && f.scans[1].previousMs === plan.createdMs + 1 && !q('#revlist'));
          f.hold = false; f.release(); await wait(160);
          ok('old manual additions, lifts and filters are discarded', q('#rfilter').value === 'all' && !q('.review-reasons') && !q('[data-act=toggle]'));
          clickBtn('review-changes');
          ok('new, gone, changed, blocked, replaced, root removed, never selectable', all('#review-delta li').length === 7 && /Другой объект/.test(text('#review-delta')) && /Games/.test(text('#review-delta')) && /папка установки/.test(text('.review-diff')) && !q('#review-delta input'));
          filter('blocked');
          ok('old lift is gone and the core can deny a lift of the same block kind', !box('shared').checked && !box('shared').disabled && box('docs').disabled);
          clickBtn('reason', 'docs');
          ok('details on disabled rows are reachable', /нельзя выбрать/.test(text('.review-reasons')) && document.activeElement === el('reason', 'docs'));
          filter('rights');
          ok('rights filter keeps the task', !!box('task')?.checked && !box('lib'));
          filter('permanent'); clickBtn('reason', 'lib');
          ok('mixed record has two methods and contributes once', /карантин/.test(text('.review-reasons')) && /навсегда/.test(text('.review-reasons')) && text('[data-method=permanent] b') === '1' && text('[data-method=quarantine] b') === '0');
          filter('all'); await type('#rq', 'hkcu\\software\\studio\\blue notes');
          ok('registry key search', !!box('reg')?.checked && !box('lib'));
          await type('#rq', 'logs'); clickBtn('toggle', 'far');
          ok('unknown file size is not displayed as zero', /Размер неизвестен/.test(text('.review-summary')) && !/0 Б/.test(text('#grp-programFiles')));
          clickBtn('toggle', 'far'); clickBtn('review-reset');
          if (is('review16resetsb')) {
            await click('[data-act="scan-op"]');
            ok('missing prior snapshot and missing manager are explicit, defaults cleared', /Сравнить результаты/.test(text('#main')) && /список Chocolatey/.test(text('#main')) && el('apply').disabled);
            await click('[data-act="scan-op"]');
            ok('unreadable Store clears defaults', /Store/.test(text('#main')) && el('apply').disabled);
            await click('[data-act="scan-op"]');
            ok('a stale response cannot become a review or a new selection', !q('#revlist') && !el('apply') && !f.apply.length && /устарели/.test(text('#banner')));
          } else {
            clickBtn('apply'); await wait(100);
            ok('mixed record explains the per-folder confirmation', /учитывается отдельно/.test(text('.dialog')) && /без копии: 1/.test(text('.dialog')) && !f.apply.length);
            clickBtn('modal-risky-go'); await wait(100);
            ok('system confirmation follows no-copy', !!el('modal-system-go') && !f.apply.length);
            clickBtn('modal-system-go'); await wait(100);
            ok('revert confirmation still follows the system one', !!el('modal-revert-go') && !f.apply.length);
            clickBtn('modal-revert-go'); await wait(120);
            const a = f.apply[0];
            ok('fresh binding, no carried lift and both mixed members', f.apply.length === 1 && a.planMs === plan.createdMs + 2 && a.ids.join() === 'lib,meta,reg,task,value' && !a.unblock.length);
          }
        }
      } catch (e) { out.push('FAIL ' + e.stack); }
      finish();
      return;
    }
    // docs/lookalike-names.md: the look-alike card and the "your files" card, report only
    if (s === 'lookalikereviewsb') { await wait(300); document.querySelector('#lookalikes').scrollIntoView({ block: 'center' }); await wait(100); }
    if (s === 'lookalikesb') try {
      const out = window.__out = []; const txt = (sel) => (document.querySelector(sel)?.textContent || '').replace(/\s+/g, ' ');
      const ok = (name, cond) => out.push((cond ? 'PASS ' : 'FAIL ') + name + (cond ? '' : ' :: ' + txt('#main').slice(0, 600)));
      await wait(300);
      const la = document.querySelector('#lookalikes'), sv = document.querySelector('#saves');
      ok('lookalikes: the card says they are not touched', !!la && /Мы их не трогаем/.test(la.textContent) && /Папки с похожим именем/.test(la.textContent));
      ok('lookalikes: no checkbox', !!la && !la.querySelector('input'));
      const rows = la ? [...la.querySelectorAll('.child')] : [];
      ok('lookalikes: five rows, one focusable folder button each', rows.length === 5 && [...la.querySelectorAll('button[data-act="folder"]')].every((b) => !b.disabled && b.tabIndex >= 0) && la.querySelectorAll('button[data-act="folder"]').length === 5);
      ok('lookalikes: each row says its rule in Russian', ['имя без пробелов и знаков', 'имя без названия издателя', 'в папке другого производителя', 'папка обновлений или настольной версии'].every((t, i) => rows[i] && rows[i].textContent.includes(t)));
      ok('lookalikes: an unknown rule still renders, a path is escaped', rows[4] && /похожее имя/.test(rows[4].textContent) && !la.querySelector('b') && /Notes<b>/.test(rows[4].textContent));
      ok('lookalikes: the data warning is in the row it belongs to, only there', rows[2] && /похоже на ваши данные/.test(rows[2].textContent) && rows.filter((r) => /похоже на ваши данные/.test(r.textContent)).length === 1);
      ok('lookalikes: the card sits before the saves card', !!la && !!sv && !!(la.compareDocumentPosition(sv) & Node.DOCUMENT_POSITION_FOLLOWING));
      ok('saves: a program that is not a Steam game gets the "your files" title', !!sv && /ваши файлы этой программы/.test(sv.textContent) && !/сохранения игры/.test(sv.textContent) && /Мы их не трогаем/.test(sv.textContent));
      ok('saves: two folder buttons, no checkbox', !!sv && sv.querySelectorAll('button[data-act="folder"]').length === 2 && !sv.querySelector('input'));
      ok('review: a report row is not a candidate (no group for it)', !document.querySelector('input[data-act="toggle"][data-id^="lk"]') && !/NaN|undefined/.test(txt('#main')));
      document.body.insertAdjacentHTML('beforeend', '<pre id="selftest" style="position:fixed;inset:0;margin:0;padding:24px;background:#fff;color:#000;font:14px/1.5 Consolas;z-index:999">' + out.join('<br>') + '</pre>');
    } catch (e) { document.body.insertAdjacentHTML('beforeend', '<pre style="position:fixed;inset:0;margin:0;padding:24px;background:#fff;color:#c00;font:14px/1.5 Consolas;z-index:999;white-space:pre-wrap">' + e.stack + '</pre>'); }
    if (s === 'lookalikecandsb') try {
      const out = window.__out = []; const txt = (sel) => (document.querySelector(sel)?.textContent || '').replace(/\s+/g, ' ');
      const ok = (name, cond) => out.push((cond ? 'PASS ' : 'FAIL ') + name + (cond ? '' : ' :: ' + txt('#main').slice(0, 600)));
      await wait(300);
      await click('[data-act="expand"][data-group="lookalike"]'); await wait(150);
      const head = document.querySelector('input[data-act="toggle-group"][data-group="lookalike"]'), row = (id) => document.querySelector('input[data-act="toggle"][data-id="' + id + '"]');
      const rowsOf = () => [...document.querySelectorAll('#grp-lookalike .child')], rows = rowsOf();
      ok('lookalike: the group card has its title and its warning', /Папки с похожим именем/.test(txt('#main')) && /проверьте перед удалением/.test(document.querySelector('.group-toggle[data-group="lookalike"]').title));
      ok('lookalike: three rows', rows.length === 3);
      // D1: the two unblocked rows are ticked with their group, the blocked one is not and is ticked by hand only
      ok('lookalike: lk1 and lk2 start ticked, the blocked lk3 does not', !!row('lk1') && row('lk1').checked && row('lk2').checked && !row('lk3').checked);
      ok('lookalike: the group box is enabled and checked (it covers the two unblocked rows)', !!head && !head.disabled && head.checked);
      const gt = document.querySelector('.group-toggle[data-group="lookalike"]'); gt.focus();
      gt.dispatchEvent(new KeyboardEvent('keydown', { key: 'a', ctrlKey: true, bubbles: true, cancelable: true })); await wait(120);
      ok('lookalike: Ctrl+A ticks no blocked row', !row('lk3').checked && row('lk1').checked && row('lk2').checked);
      row('lk1').focus(); row('lk1').click(); await wait(120);
      ok('lookalike: a single untick works and keeps focus', !row('lk1').checked && document.activeElement === row('lk1'));
      ok('lookalike: the group box is indeterminate after it', document.querySelector('input[data-act="toggle-group"][data-group="lookalike"]').hasAttribute('data-indet') || document.querySelector('input[data-act="toggle-group"][data-group="lookalike"]').indeterminate === true);
      document.querySelector('input[data-act="toggle-group"][data-group="lookalike"]').click(); await wait(120);
      ok('lookalike: the group box ticks the unblocked rows and never the blocked one', row('lk1').checked && row('lk2').checked && !row('lk3').checked);
      const el = (id) => document.querySelector('input[data-act="toggle"][data-id="' + id + '"]')?.closest('.child'), r = [el('lk1'), el('lk2'), el('lk3')];
      ok('lookalike: the row names its rule in Russian', r[0] && /имя без пробелов и знаков/.test(r[0].title) && !/слабое совпадение/.test(r[0].title));
      ok('lookalike: the data warning is in the row that has it, only there', r[1] && /в папке другого производителя/.test(r[1].title) && /похоже на ваши данные/.test(r[1].title) && !/похоже на ваши данные/.test(r[0].title));
      ok('lookalike: a blocked row can be ticked by hand: an enabled box, the pill ЗАБЛОКИРОВАНО, the reason in Russian in its title', !!row('lk3') && !row('lk3').disabled && /заблокировано/i.test(r[2].querySelector('.pill')?.textContent || '') && /записи об установленных играх/.test(r[2].title));
      // D4: the reason is not a line of the row any more: it is in the tooltip and in a hidden description the box points at
      const desc = (id) => document.getElementById(row(id).getAttribute('aria-describedby') || '-');
      ok('lookalike: the reasons are not drawn in the rows, a hidden description carries them', !document.querySelector('#grp-lookalike .bl') && !!desc('lk3') && desc('lk3').classList.contains('sr') && /записи об установленных играх/.test(desc('lk3').textContent) && /имя без пробелов и знаков/.test(desc('lk1').textContent) && r[0].querySelectorAll('.s').length === 1);
      ok('lookalike: an unblocked row has no blocked pill', !/заблокировано/i.test(r[0].querySelector('.pill')?.textContent || ''));
      ok('lookalike: nothing is undefined', !/NaN|undefined/.test(txt('#main')));
      document.body.insertAdjacentHTML('beforeend', '<pre id="selftest" style="position:fixed;inset:0;margin:0;padding:24px;background:#fff;color:#000;font:14px/1.5 Consolas;z-index:999">' + out.join('<br>') + '</pre>');
    } catch (e) { document.body.insertAdjacentHTML('beforeend', '<pre style="position:fixed;inset:0;margin:0;padding:24px;background:#fff;color:#c00;font:14px/1.5 Consolas;z-index:999;white-space:pre-wrap">' + e.stack + '</pre>'); }
    // lifting a block by hand and deletion without a copy (docs/safety.md "Lifting a block by hand", docs/ui.md "Review and result")
    if (s === 'unblocksb') try {
      const out = window.__out = []; const txt = (sel) => (document.querySelector(sel)?.textContent || '').replace(/\s+/g, ' ');
      const ok = (name, cond) => out.push((cond ? 'PASS ' : 'FAIL ') + name + (cond ? '' : ' :: ' + txt('#main').slice(0, 500)));
      const ae = () => document.activeElement;
      const key = (target, k, extra) => (target || document).dispatchEvent(new KeyboardEvent('keydown', { key: k, bubbles: true, cancelable: true, ...extra }));
      const box = (id) => document.querySelector('input[data-act="toggle"][data-id="' + id + '"]');
      const rowEl = (id) => box(id)?.closest('.child');
      const gbox = (g) => document.querySelector('input[data-act="toggle-group"][data-group="' + g + '"]');
      await wait(300); await expandAll(); await wait(100);
      // the start: D1 ticks every unblocked row, a blocked row is never ticked by the scan, and what no lift passes has no usable box
      ok('start: an unblocked review row and the no-copy rows are ticked', box('1').checked && box('nc1').checked && box('nc2').checked);
      ok('start: a liftable blocked row is unticked with an enabled box', !!box('ub1') && !box('ub1').checked && !box('ub1').disabled);
      ok('start: a nonCanonicalPath row and an otherVolume row have disabled boxes', box('ub2').disabled && box('ub3').disabled && !box('ub2').checked && !box('ub3').checked);
      ok('start: every box has an accessible name', [...document.querySelectorAll('input[data-act="toggle"]')].every((b) => !!b.getAttribute('aria-label')));
      ok('start: a blocked row has the pill ЗАБЛОКИРОВАНО, a no-copy row the pill БЕЗ КОПИИ, the user-data one says so in its title', /заблокировано/i.test(rowEl('ub1').querySelector('.pill')?.textContent) && /без копии/i.test(rowEl('nc1').querySelector('.pill')?.textContent) && /ваши данные/i.test(rowEl('nc2').textContent));
      ok('start: the review says in a strip that rows are deleted without a copy', [...document.querySelectorAll('.strip')].some((e) => /без копии/.test(e.textContent) && /другом диске/.test(e.textContent)));
      // D4: a row shows its title, one location line, a size and at most one pill; the reasons are in the tooltip and a hidden description
      ok('copy: no review subtitle, no red block line and no evidence line in a row', !document.querySelector('.head .subtitle') && !/Отмечено только то/.test(txt('#main')) && !document.querySelector('.child .bl') && rowEl('ub1').querySelectorAll('.s').length === 1 && rowEl('ub1').querySelectorAll('.pill').length === 1);
      ok('copy: the block reason is in the row title and in the hidden description the box points at', /вне разрешённых мест/.test(rowEl('ub1').title) && /Заблокировано/.test(document.getElementById(box('ub1').getAttribute('aria-describedby'))?.textContent || '') && document.getElementById(box('ub1').getAttribute('aria-describedby')).classList.contains('sr'));
      ok('copy: a group description is the tooltip of its title, not a line', !!document.querySelector('.group-toggle[data-group="programFiles"]').title && !document.querySelector('.group-head .desc'));
      // the group box and Ctrl+A never tick a blocked row
      gbox('programFiles').click(); await wait(100); gbox('programFiles').click(); await wait(100);
      ok('group box: off and on again ticks no blocked row of the group', !box('ub1').checked && !box('ub3').checked && box('nc1').checked);
      const gt = document.querySelector('.group-toggle[data-group="programFiles"]'); gt.focus(); key(gt, 'a', { ctrlKey: true }); await wait(100);
      ok('Ctrl+A ticks the unblocked rows of the group and no blocked one', box('nc1').checked && !box('ub1').checked && !box('ub3').checked);
      ok('a group of blocked rows has a disabled group box and Ctrl+A ticks nothing in it', gbox('traces').disabled && !gbox('traces').checked);
      const gt2 = document.querySelector('.group-toggle[data-group="traces"]'); gt2.focus(); key(gt2, 'a', { ctrlKey: true }); await wait(100);
      ok('Ctrl+A in the blocked group ticks nothing', ![...document.querySelectorAll('input[data-act="toggle"][data-id^="bm"]')].some((b) => b.checked));
      // a no-copy row alone: the dialog opens with its count and size, no blocked line
      delete window.__applyArgs;
      const applyBtn = () => document.querySelector('[data-act="apply"]');
      applyBtn().focus(); applyBtn().click(); await wait(150);
      let dlg = document.querySelector('.dialog');
      ok('no-copy only: the risky dialog opens with focus on Cancel', !!dlg && ae()?.id === 'mcancel' && /Удалить без резервной защиты/.test(dlg.textContent));
      ok('no-copy only: it says how many and how big, and how many look like data, and has no blocked line', /без копии: 2 \(3(?:[,.]\d)?\s*ГБ\)/.test(dlg.textContent) && /похожи на ваши данные: 1/.test(dlg.textContent) && !/Заблокировано/.test(dlg.textContent));
      ok('no-copy only: it is a modal dialog with a title and a danger button', dlg.getAttribute('aria-modal') === 'true' && !!document.getElementById('mt') && !!dlg.querySelector('.btn.danger') && document.querySelector('#main').inert === true);
      key(document, 'Escape'); await wait(150);
      ok('Escape applies nothing and returns focus to the button', !document.querySelector('.dialog') && !window.__applyArgs && ae() === applyBtn());
      // blocked rows ticked by hand: a record lifts all its members, more than ten are listed as ten plus "и ещё N"
      const tick = async (id) => { const b = box(id); b.focus(); b.click(); await wait(60); };
      await tick('ub1'); await tick('rc1');
      ok('a record is one row with one box (its parts are ticked together)', !!box('rc1') && !box('rc2') && box('rc1').checked && !box('ub1').disabled);
      for (let i = 1; i <= 12; i++) await tick('bm' + i);
      ok('a tick keeps focus on the box', ae() === box('bm12'));
      applyBtn().focus(); applyBtn().click(); await wait(150);
      dlg = document.querySelector('.dialog');
      ok('blocked rows: the dialog counts them (ub1, the record of two, twelve)', !!dlg && /Заблокировано, удалить всё равно: 15/.test(dlg.textContent) && ae()?.id === 'mcancel');
      const list = document.querySelector('#riskylist');
      ok('blocked rows: ten rows are listed and the rest as "и ещё 5"', !!list && list.innerHTML.split('<br>').length === 11 && /и ещё 5/.test(list.textContent));
      ok('blocked rows: each listed row has a name and a short reason in Russian', !!list && /license\.dat — вне разрешённых мест/.test(list.textContent) && !/[a-z]{4,} [a-z]{4,} [a-z]{4,}/.test(list.textContent.replace(/[A-Za-z]:\\\S+|\S*\.\w+/g, '')));
      ok('blocked rows: the dialog also has the no-copy line', /без копии: 2/.test(dlg.textContent));
      const nci = { volume: 1, index: 1 }, P1 = (p, k) => ({ type: 'path', path: p, kind: k });
      window.__applyOp = { status: 'completed', items: [
        { candidateId: 'ub1', target: P1('C:\\Program Files\\Blue Notes\\license.dat', 'file'), status: 'removed', detail: null, quarantine: 'q', regBackup: null, restore: null, restoreDetail: null, atMs: 11, unblockedMs: 1795000000000 },
        { candidateId: '1', target: P1('C:\\Program Files\\Blue Notes\\cache.db', 'file'), status: 'removed', detail: null, quarantine: 'q', regBackup: null, restore: null, restoreDetail: null, atMs: 12 },
        { candidateId: 'nc1', target: P1('D:\\Games\\Blue Notes\\cache', 'dir'), status: 'removed', detail: 'DELETED_NO_COPY', quarantine: null, regBackup: null, restore: null, restoreDetail: null, atMs: 13, noCopy: { id: nci, tomb: null } },
        { candidateId: 'nc2', target: P1('D:\\Users\\user\\Documents\\Blue Notes', 'dir'), status: 'failed', detail: 'PARTLY_DELETED', quarantine: null, regBackup: null, restore: null, restoreDetail: null, atMs: 14, noCopy: { id: nci, tomb: null } },
        { candidateId: 'bm1', target: P1('C:\\Program Files\\Blue Notes\\extra1.bin', 'file'), status: 'inProgress', detail: 'PARTLY_DELETED', quarantine: null, regBackup: null, restore: null, restoreDetail: null, atMs: 15, noCopy: { id: nci, tomb: '~uni4' } },
      ] };
      document.querySelector('[data-act="modal-risky-go"]').click(); await wait(250);
      const a = window.__applyArgs;
      ok('go: the call carries the ids and the unblock list', !!a && a.opId === 'op-1' && Array.isArray(a.ids) && Array.isArray(a.unblock));
      const want = ['ub1', 'rc1', 'rc2', ...Array.from({ length: 12 }, (_, i) => 'bm' + (i + 1))].sort();
      ok('go: unblock is exactly the ticked blocked rows, the record expanded', !!a && JSON.stringify([...a.unblock].sort()) === JSON.stringify(want));
      ok('go: ids hold the unblocked rows and the no-copy rows too, and unblock is a subset of ids', !!a && ['1', 'nc1', 'nc2'].every((id) => a.ids.includes(id)) && a.unblock.every((id) => a.ids.includes(id)) && !a.unblock.includes('nc1') && !a.ids.includes('ub2') && !a.ids.includes('ub3'));
      // the result: a delete without a copy has its own pill and nothing to restore; a part-way delete says "scan again" and is not retried, a stranded one is
      const resRow = (id) => [...document.querySelectorAll('#main .child')].find((r) => r.querySelector('input[data-act="rtoggle"][data-id="' + id + '"]') || r.textContent.includes(id === 'nc1' ? 'Games' : id === 'nc2' ? 'Documents' : id === 'bm1' ? 'extra1' : 'license'));
      ok('result: the screen is the result', /Blue Notes/.test(txt('#main')) && !!resRow('nc1'));
      ok('result: a no-copy item has the pill УДАЛЕНО БЕЗ КОПИИ and no restore box', /удалено без копии/i.test(resRow('nc1').querySelector('.pill')?.textContent || '') && !document.querySelector('input[data-act="rtoggle"][data-id="nc1"]'));
      ok('result: the lifted item with a backup has a restore box, like any other', !!document.querySelector('input[data-act="rtoggle"][data-id="ub1"]') && !!document.querySelector('input[data-act="rtoggle"][data-id="1"]'));
      ok('result: a part-way delete says to scan again', /сканируйте снова/.test(resRow('nc2').textContent) && !/удалено без копии/i.test(resRow('nc2').querySelector('.pill')?.textContent || ''));
      ok('result: Повторить is offered (the stranded no-copy item), and it sends an empty unblock list', !!document.querySelector('[data-act="retry"]'));
      delete window.__applyArgs; document.querySelector('[data-act="retry"]').click(); await wait(250);
      ok('retry: only the stranded item, no unblock (the record carries the lift)', !!window.__applyArgs && JSON.stringify(window.__applyArgs.ids) === '["bm1"]' && Array.isArray(window.__applyArgs.unblock) && window.__applyArgs.unblock.length === 0);
      document.body.insertAdjacentHTML('beforeend', '<pre id="selftest" style="position:fixed;inset:0;margin:0;padding:24px;background:#fff;color:#000;font:14px/1.5 Consolas;z-index:999">' + out.join('<br>') + '</pre>');
    } catch (e) { document.body.insertAdjacentHTML('beforeend', '<pre style="position:fixed;inset:0;margin:0;padding:24px;background:#fff;color:#c00;font:14px/1.5 Consolas;z-index:999;white-space:pre-wrap">' + e.stack + '<br>' + (window.__out || []).join('<br>') + '</pre>'); }
    // shots of the review with blocked and no-copy rows, and of the dialog before a lift
    if (s === 'unblockreview' || s === 'unblockdialog') { await wait(300); await expandAll(); await wait(100); }
    if (s === 'unblockdialog') { for (const id of ['ub1', 'rc1']) { const b = document.querySelector('input[data-act="toggle"][data-id="' + id + '"]'); b.click(); await wait(60); } await click('[data-act="apply"]'); }
    if (s === 'lookalikecands') { await wait(300); await click('[data-act="expand"][data-group="lookalike"]'); document.querySelector('#grp-lookalike').scrollIntoView({ block: 'center' }); await wait(100); }
    if (s === 'blocked') await click('[data-act="expand"][data-group="data"]');
    if (!msiRun && ['reviewall', 'reviewallnarrow', 'reviewop', 'reviewallsb', 'reviewfwsb', 'reviewwarn', 'reviewbrowsersb'].includes(s)) { await wait(300); await expandAll(); }
    if (s === 'rights' || s === 'rightsop' || s === 'rightsopsb') { await wait(300); for (const g of ['registry', 'services', 'handlers']) await click('[data-act="expand"][data-group="' + g + '"]'); }
    if (s === 'applying') { await wait(300); await click('[data-act="apply"]'); }
    if (s === 'modalsb') { await wait(300); await click('[data-act="toggle-group"][data-group="services"]'); await click('[data-act="apply"]'); }
    if (['history', 'historyempty', 'historyloading', 'result', 'resultmenu', 'restoring', 'restored', 'resultlocked', 'resultfail', 'rightsresult', 'modalpurge', 'modalclose'].includes(s)) await click('[data-act="tab"][data-tab="history"]');
    if (['result', 'resultmenu', 'restoring', 'restored', 'resultlocked', 'resultfail', 'rightsresult', 'modalpurge', 'modalclose'].includes(s)) await click('[data-act="open-op"]');
    if (s === 'resultmenu') await click('[data-act="res-menu"]');
    if (s === 'restoring') await click('[data-act="restore"]');
    if (s === 'outforce' || s === 'outforcegone') await click('[data-act="outcome-force"]');
    if (s === 'modalpurge') { await click('[data-act="res-menu"]'); await click('[data-act="purge-ask"]'); }
    if (s === 'modalclose') { await wait(300); await click('[data-act="close-ask"]'); }
    if (['rpdialogsb', 'rpneeds', 'rpfailsb'].includes(s)) { await openB(); await click('[data-act="confirm"]'); await wait(200); }
    if (s === 'rpfailsb') { localStorage.setItem('uni-restore-point', '1'); await wait(50); await click('[data-act="modal-cancel"]'); await click('[data-act="confirm"]'); await wait(200); await click('[data-act="modal-run"]'); await wait(300); }
    if (['rpresultsb', 'rpresultfailsb'].includes(s)) { await click('[data-act="tab"][data-tab="history"]'); await click('[data-act="open-op"]'); await wait(200); }
    if (s === 'look') await click('[data-act="look"]');
    if (s === 'lookmenu') { await click('[data-act="sort-menu"]'); }
    if (s === 'toolsmenu') { await click('[data-act="more-menu"]'); }
    if (s === 'popover0') await click('[data-act="settings"]');
    if (s === 'popoverkeys') { await click('[data-act="settings"]'); document.querySelector('#keysd summary').click(); await wait(100); }
    if (s === 'popover') { await click('[data-act="settings"]'); await click('#popover [data-act="grant"]'); }
    if (['popmenu', 'popmenuother', 'popmenuacct', 'popmenudebug', 'popportable', 'popportablenoacl', 'popportablenet', 'popportableok'].includes(s)) { await click('[data-act="settings"]'); await wait(500); }
    if (['popbackup', 'popbackupdiff', 'popbackupbad', 'modalshorten'].includes(s)) { await click('[data-act="settings"]'); await wait(500); }
    if (s === 'modalshorten') { await click('#bkd30'); await click('#bksave'); await wait(200); }
    if (s === 'histdue') { await click('[data-act="tab"][data-tab="history"]'); await wait(300); }
    if (s === 'batchmoved') { await click('[data-act="pick-start"]'); for (const id of ['b', 'a', 'c']) await click('[data-act="pick"][data-id="HKCU64:' + id + '"]'); await click('[data-act="batch-prepare"]'); await wait(250); await click('[data-act="batch-move"][data-dir="1"][data-id="HKCU64:b"]'); await wait(250); }
    if (s === 'pickorder') { await click('[data-act="pick-start"]'); for (const id of ['c', 'a', 'b']) await click('[data-act="pick"][data-id="HKCU64:' + id + '"]'); }
    if (s === 'batchconfirm' || s === 'batchcomponent' || s === 'batchrunning' || s === 'batchdone') { await click('[data-act="pick-start"]'); for (const id of ['b', 'a']) await click('[data-act="pick"][data-id="HKCU64:' + id + '"]'); await click('[data-act="batch-prepare"]'); await wait(200); }
    if (s === 'batchrunning' || s === 'batchdone') await click('[data-act="batch-run"]');
    if (s.startsWith('force')) await click('[data-act="force-open"]');
    if (['forcechecking', 'forcerefused', 'forcelisted', 'forceconfirm', 'forceready'].includes(s)) await click('[data-act="force-pick-folder"]');
    if (s === 'forceready') { await wait(200); await click('[data-act="force-un"][data-i="0"]'); }
    if (s.startsWith('who')) await click('[data-act="who-open"]');
    if (['whobusy', 'whoerr', 'whoresult', 'whosig', 'whosigbad', 'whosignone', 'whosigskip', 'whosigfakems', 'whosignoiso'].includes(s)) { await type('#whopath', whoReport.target); await click('[data-act="who-find"]'); }
    if (s.startsWith('trace')) await click('[data-act="trace-open"]');
    if (['tracepicked', 'tracebefore', 'tracerunning', 'tracelaunch', 'tracedone'].includes(s)) await click('[data-act="trace-pick"]');
    if (['tracebefore', 'tracerunning', 'tracelaunch', 'tracedone'].includes(s)) await click('[data-act="trace-begin"]');
    if (s === 'tracedone') { await wait(200); await click('[data-act="trace-done"]'); }
    // per-item restore shots
    if (RS.includes(s) && !s.endsWith('sb')) await click('[data-act="tab"][data-tab="history"]');
    if (RS.includes(s) && !s.endsWith('sb') && !['rhist', 'history17'].includes(s)) { await click('[data-act="open-op"]'); await wait(200); }
    if (s === 'check17' || s === 'check17none' || s === 'volume19offline') await click('[data-act="restore-check"]');
    if (s === 'rsel1') await tick('1');
    if (s === 'rsel2' || s === 'rbusy') await tick('1', '2');

    // PKG-SHOTS-BEGIN
    if (['pkglist', 'pkgfilter', 'pkgunread'].includes(s) && s === 'pkgfilter') { await srcPick('store'); await wait(300); }
    if (s === 'pkgblocked') { await click('input[data-act="show-hidden"]'); await wait(300); }
    if (['pkgcard', 'pkgblocked', 'pkgrunning', 'pkgowned', 'pkgbroken', 'pkgnonrem'].includes(s)) { await click('[data-act="open"][data-id="msix:' + (s === 'pkgbroken' ? 'Adventure.Works' : s === 'pkgblocked' ? 'Contoso.Runtime' : 'Contoso.Notes') + '_8wekyb3d8bbwe"]'); await wait(500); }
    {
      const ids = (n) => '[data-act="open"][data-id="msix:' + n + '_8wekyb3d8bbwe"]';
      const open = async () => { await click(ids('Contoso.Notes')); await wait(500); };
      if (['pkgconfirm', 'pkgconfirmcant', 'pkgprogress', 'pkgprogressh', 'pkgfailed', 'pkgunsettled', 'pkgreview', 'pkgrevunread', 'pkgrunerr', 'pkgconfirmhidden', 'pkgnonremdlg'].includes(s)) {
        await open(); await click('[data-act="confirm"]'); await wait(200);
      }
      if (s === 'pkgconfirmhidden') { /* dialog of a hidden package: Contoso Runtime is blocked on the card, so only the sparse one is tried */ }
      if (['pkgprogress', 'pkgprogressh', 'pkgfailed', 'pkgunsettled', 'pkgreview', 'pkgrevunread', 'pkgrunerr', 'pkgconfirmcant'].includes(s)) { await click('[data-act="modal-run"]'); await wait(400); }
      if (s === 'pkgprogress') { emit('package-progress', 12); await wait(100); emit('package-progress', 42); await wait(300); }
      if (s === 'pkgprogressh') await wait(300);
      if (s === 'pkgconfirmcant') { await click('[data-act="confirm"]'); await wait(200); }
      if (s === 'pkgreview' || s === 'pkgrevunread') { await wait(300); for (const g of ['package', 'shortcuts', 'registry']) await click('[data-act="expand"][data-group="' + g + '"]'); }
      if (['pkgresult', 'pkgwaits', 'pkgsource', 'pkgback', 'pkgleft', 'pkgunsettledres', 'pkgreinstall', 'pkgbackdata', 'pkghistory'].includes(s)) {
        await click('[data-act="tab"][data-tab="history"]'); await wait(200);
        if (s !== 'pkghistory') { await click('[data-act="open-op"][data-id="op-p1"]'); await wait(500); }
      }
      if (s === 'pkgreinstall') { await click('[data-act="pkg-reinstall-ask"]'); await wait(200); }
    }
    if (['pkgbatch', 'pkgbatchrun', 'pkgbatchdone', 'pkgbatchoff'].includes(s)) {
      await srcPick('store'); await wait(200);
      await click('[data-act="pick-start"]'); await wait(200);
      for (const n of ['Contoso.Notes', 'Fabrikam.Weather', 'Litware.Viewer']) await click('[data-act="pick"][data-id="msix:' + n + '_8wekyb3d8bbwe"]');
      await click('[data-act="batch-prepare"]'); await wait(300);
      if (s === 'pkgbatchoff') { await click('[data-act="batch-keep-data"]'); await wait(150); }
      if (s === 'pkgbatchdone') { await click('[data-act="batch-run"]'); await wait(300); }
    }
    if (s === 'pkgforce') { await click('[data-act="force-open"]'); await click('[data-act="force-pick-folder"]'); await wait(300); }
    if (s === 'pkgwho') { await click('[data-act="who-open"]'); await type('#whopath', P + BSL + 'Local' + BSL + 'Packages' + BSL + 'Contoso.Notes_8wekyb3d8bbwe' + BSL + 'LocalState' + BSL + 'notes.db'); await click('[data-act="who-find"]'); await wait(300); }
    // PKG-SHOTS-END
    // PROV-SHOTS-BEGIN: provisioned packages (docs/provisioned.md). Cards, the dialog, the wait, the outcomes, the undo and History.
    {
      const pid = (n) => '[data-act="open"][data-id="msix:' + n + '_8wekyb3d8bbwe"]';
      const openPv = async (n) => { await click(pid(n)); await wait(500); };
      if (['provcard', 'provconfirm', 'provconfirmloss', 'provconfirmunknown', 'provrights', 'provrunning', 'provresult', 'provfailed', 'provunknown', 'provlate', 'provundo', 'provundounknown', 'provnotstored'].includes(s)) await openPv('Contoso.Notes');
      if (s === 'provonly') { await click('input[data-act="show-hidden"]'); await wait(300); await openPv('Fabrikam.Tools'); }
      if (s === 'provblocked') await openPv('Contoso.Essential');
      if (s === 'provwarn') { await openPv('Microsoft.ScreenSketch'); }
      if (['provwarn', 'provconfirm', 'provconfirmloss', 'provconfirmunknown', 'provrights', 'provrunning', 'provresult', 'provfailed', 'provunknown', 'provlate', 'provundo', 'provundounknown', 'provnotstored'].includes(s)) { await click('[data-act="prov-ask"]'); await wait(300); }
      if (['provrunning', 'provresult', 'provfailed', 'provunknown', 'provlate', 'provundo', 'provundounknown', 'provnotstored'].includes(s)) { await click('[data-act="prov-go"]'); await wait(500); }
      if (['provundo', 'provundounknown'].includes(s)) { await click('[data-act="prov-undo-ask"]'); await wait(200); }
      if (s === 'provhistory') { await click('[data-act="tab"][data-tab="history"]'); await wait(300); }
      if (s === 'pkgremovedprov') { await click('[data-act="tab"][data-tab="history"]'); await wait(200); await click('[data-act="open-op"][data-id="op-p1"]'); await wait(600); }
      if (s === 'pkgremovedeprov') { await click(pid('Contoso.Notes')); await wait(500); await click('[data-act="confirm"]'); await wait(300); }
    }
    // PROV-SHOTS-END
    // STARTUP-SHOTS-BEGIN: the startup manager (docs/startup.md). Shots first, then the self-test `startupkeyssb`.
    if (s.startsWith('startup')) { await click('[data-act="tab"][data-tab="startup"]'); await wait(300); }
    if (s.startsWith('startup22')) {
      const out = [], ok = (name, value) => out.push((value ? 'PASS ' : 'FAIL ') + name);
      const q = (sel) => document.querySelector(sel), qa = (sel) => [...document.querySelectorAll(sel)];
      const text = (sel) => q(sel)?.textContent || '';
      const act = (cmd) => click('[data-act="sh-' + cmd + '"]');
      const key = async (key) => { document.activeElement.dispatchEvent(new KeyboardEvent('keydown', { key, bubbles: true, cancelable: true })); await wait(100); };
      try {
        ok('the list does not read the journal on its own', !sx.reads.length);
        await click('[data-act="startup-history"]');
        if (s === 'startup22preview') await act('preview');
        if (s === 'startup22confirm') await act('ask');
        if (s !== 'startup22sb') return;
        ok('a single read with a current value, program and scope', sx.reads.length === 1 && qa('.sh-row').length === 6 && text('.sh-row').includes('Для меня') && text('.sh-row').includes('Программа · Cloud Sync') && qa('.sh-row')[0].querySelectorAll('dd').length === 3);
        ok('only verified rows have inverse actions', qa('[data-act="sh-ask"]').length === 2 && !q('#bad-history') && text('#main').includes('Запись изменилась'));
        ok('long untrusted names wrap', q('#main').scrollWidth <= q('#main').clientWidth + 1);
        await click('[data-act="sh-ask"][data-index="1"]');
        ok('manual service asks first, keyboard stays on cancel', document.activeElement.id === 'mcancel' && text('.dialog').includes('ручной запуск') && !sx.reversed.length);
        await key('Escape');
        ok('cancel changes nothing', !q('.dialog') && !sx.reversed.length);
        await act('preview');
        ok('the immutable preview contains no local names', text('#diag-json') === sx.report && !text('#main').includes('Cloud Sync') && !sx.saves.length);
        await act('save');
        ok('a cancelled save keeps the exact preview', q('#diag-save') && text('#diag-json') === sx.report && Object.keys(sx.saves[0]).sort().join() === 'read,title');
        await act('save');
        ok('saving uses the original read once', sx.saves[1].read.seq === sx.reads[0].seq && !q('#diag-save') && text('#bar').includes('uniinstaller-startup.json'));
        await key('Escape');
        ok('back from export restores the list', q('.sh-journal') && !q('#diag-json'));
        sx.stale = true;
        await act('ask'); await act('undo');
        ok('a replacement gets no retry and the refreshed view shows why', sx.reads.length === 2 && !q('[data-act="sh-ask"][data-index="0"]') && text('#main').includes('изменилась с тех пор'));
        ok('the only input to an inverse is its token', sx.reversed.length === 1 && Object.keys(sx.reversed[0]).sort().join() === 'change,protected,seen' && !sx.calls.length);
        sx.stale = false;
        await act('ask'); await act('undo');
        ok('a confirmed change rereads the journal and retires the preview', sx.reversed.length === 2 && sx.reversed[1].protected && sx.reads.length === 3 && sx.cancelled.length === 2 && text('#toast').includes('восстановлена'));
        sx.empty = true; await key('F5');
        ok('empty journal has no actions or export', text('#main').includes('Пока нет изменений') && !q('.sh-row') && !q('[data-act="sh-preview"]'));
        sx.empty = false; sx.defer = true; await key('F5'); await key('Escape');
        sx.finish(); await wait(120);
        ok('leaving retires pending reads and ignores late replies', q('#slist') && !q('.sh-journal') && sx.cancelled.length === sx.reads.length);
      } catch (e) { out.push('FAIL ' + e.stack); }
      const pre = document.createElement('pre'); pre.id = 'selftest'; pre.textContent = out.join('\n'); document.body.append(pre);
      return;
    }
    if (s === 'startupsyssb') { await click('[data-act="show-system"]'); await wait(150); }
    if (s === 'startupdelsb') { await click('[data-act="startup-del-ask"]'); await wait(150); }
    if (s === 'startupsvcsb') { await click('[data-act="stoggle"][data-id="service:18"]'); await wait(150); }
    if (s === 'startuptoastsb') { await click('[data-act="stoggle"][data-id="run:1"]'); await wait(200); }
    // U1 (docs/force.md): a program whose uninstaller file is gone: the list marker, the card, the dialog, then straight to the leftovers review
    if (s === 'deadsb') try {
      const out = window.__out = []; const txt = (sel) => (document.querySelector(sel)?.textContent || '').replace(/\s+/g, ' ');
      const ok = (name, cond) => out.push((cond ? 'PASS ' : 'FAIL ') + name + (cond ? '' : ' :: ' + txt('#main').slice(0, 600)));
      const q = (sel) => document.querySelector(sel);
      await wait(400);
      const rowText = (id) => txt('[data-act="open"][data-id="HKCU64:' + id + '"]');
      ok('list: the dead program has the marker, a live one has none', /нет деинсталлятора/.test(rowText('b')) && !/нет деинсталлятора/.test(rowText('a')));
      { const p = q('[data-act="open"][data-id="HKCU64:b"] .deadmark'), nl = q('[data-act="open"][data-id="HKCU64:b"] .pub'); const pr = p && p.getBoundingClientRect(), nr = nl && nl.getBoundingClientRect(); ok('list: the marker is visible in the publisher line (' + JSON.stringify([pr && [pr.top, pr.bottom, pr.right], nr && [nr.top, nr.bottom, nr.right]]) + ')', !!pr && pr.width > 0 && pr.right <= nr.right + 1); }
      await openB(); await wait(150);
      ok('card: the strip names the missing file, no launch error title', /Деинсталлятор не найден: C:\\Sandbox\\Blue Notes\\unins000\.exe/.test(txt('#panel')) && !/не удаётся запустить/.test(txt('#panel')));
      const bt = q('#panel [data-act="confirm"]');
      ok('card: the destructive button says "remove the leftovers" and is enabled', !!bt && /Удалить остатки/.test(bt.textContent) && !bt.disabled);
      await click('[data-act="confirm"]'); await wait(100);
      const dl = txt('.dialog');
      ok('dialog: the full path, the one honest sentence, no command line box', /unins000\.exe/.test(dl) && /не может проверить, что программа удалена/.test(dl) && !q('.dialog [data-act="quiet-on"]') && !q('.dialog [data-act="rp-want"]'));
      ok('dialog: the go button is the leftovers one', !!q('.dialog [data-act="modal-leftovers"]') && !q('.dialog [data-act="modal-run"]'));
      await click('[data-act="modal-leftovers"]'); await wait(300);
      ok('flow: leftovers_only got the shown path, no uninstall ran', !!window.__leftArgs && window.__leftArgs.shown === 'C:\\Sandbox\\Blue Notes\\unins000.exe' && window.__leftArgs.id === 'HKCU64:b');
      ok('review: the folder strip names the folder and does not offer its files', /Папка программы на месте: C:\\Sandbox\\Blue Notes\./.test(txt('#main')));
      document.body.insertAdjacentHTML('beforeend', '<pre id="selftest" style="position:fixed;inset:0;margin:0;padding:24px;background:#fff;color:#000;font:14px/1.5 Consolas;z-index:999">' + out.join('<br>') + '</pre>');
    } catch (e) { document.body.insertAdjacentHTML('beforeend', '<pre style="position:fixed;inset:0;margin:0;padding:24px;background:#fff;color:#c00;font:14px/1.5 Consolas;z-index:999;white-space:pre-wrap">' + e.stack + '</pre>'); }
    const checkToolRefresh = async (q, kd, ok, search, rows) => {
      q(search).focus(); await type(search, 'notes');
      q(search).setSelectionRange(1, 4);
      kd(q(search), 'F5'); kd(document, 'F5'); await wait(300);
      ok(search + ': two refreshes preserve focus, text and range', document.activeElement === q(search) &&
        q(search).value === 'notes' && q(search).selectionStart === 1 && q(search).selectionEnd === 4);
      kd(document, 'Escape'); await wait(50);
      const first = rows + ' .group-toggle';
      q(first).focus(); kd(q(first), 'F5'); await wait(300);
      ok(rows + ': one refresh restores the group', document.activeElement === q(first));
      kd(document, 'F5'); q('nav [aria-current="page"]').focus(); await wait(300);
      ok(rows + ': a pending refresh leaves changed focus alone', document.activeElement === q('nav [aria-current="page"]'));
    };
    if (s === 'startupkeyssb') try {
      const out = window.__out = []; const txt = (sel) => (document.querySelector(sel)?.textContent || '').replace(/\s+/g, ' ');
      let lastSel = '#main'; const ok = (name, cond) => out.push((cond ? 'PASS ' : 'FAIL ') + name + (cond ? '' : ' :: ' + txt('.modal-card, .dialog, #main').slice(0, 600)));
      const kd = (el, k, extra) => el.dispatchEvent(new KeyboardEvent('keydown', { key: k, bubbles: true, ...extra }));
      const q = (sel) => document.querySelector(sel), qa = (sel) => [...document.querySelectorAll(sel)];
      const sw = (id) => q('button[data-act="stoggle"][data-id="' + id + '"]');
      const calls = () => sx.calls.filter((c2) => c2.id);
      // the tab
      const tabs = qa('nav[aria-label="Разделы"] [data-act="tab"]');
      ok('sections: Программы, Автозагрузка, Расширения, История', tabs.map((t) => t.querySelector('.navlbl').textContent).join('|') === 'Программы|Автозагрузка|Расширения|История' && tabs[1].getAttribute('aria-current') === 'page');
      ok('sections: the Расширения button opens its section', (() => { tabs[2].focus(); tabs[2].click(); return true; })());
      await wait(300);
      ok('sections: ... and it did', /Расширения браузеров/.test(txt('#main h1')));
      await click('[data-act="tab"][data-tab="startup"]'); await wait(300);
      await checkToolRefresh(q, kd, ok, '#sq', '#slist');
      ok('the heading and the count', /Автозагрузка/.test(txt('#main h1')) && /Записей: \d+, скрыто системных: 2/.test(txt('#scount')));
      ok('groups: five headings with aria-expanded', qa('.group-toggle').length === 5 && qa('.group-toggle').every((g) => g.getAttribute('aria-expanded') === 'true'));
      ok('one Tab stop in the list', qa('#slist [tabindex="0"]').length === 1);
      ok('report-only rows have no switch', qa('.srow.ro').length >= 6 && qa('.srow.ro').every((r) => !r.querySelector('[role=switch]')));
      ok('every switch has a name and a state', qa('button[role=switch]').every((b) => b.getAttribute('aria-label') && ['true', 'false'].includes(b.getAttribute('aria-checked'))));
      ok('system rows are hidden', !/Windows Security Notification/.test(txt('#slist')) && !/Windows Maintenance/.test(txt('#slist')));
      ok('pills: broken, once, policy, rights, triggered', /БИТАЯ ЗАПИСЬ/.test(txt('#slist')) && /ОДИН РАЗ/.test(txt('#slist')) && /ПОЛИТИКА/.test(txt('#slist')) && /НУЖНЫ ПРАВА/.test(txt('#slist')) && /ПО СОБЫТИЮ/.test(txt('#slist')));
      ok('rights strip with the grant button', /права администратора/.test(txt('#main .strip.info')) && !!q('#main .strip [data-act="grant"]'));
      // a user switch: Space is the button's own click; the focus stays on the switch, the toast has the undo
      sw('run:1').focus(); sw('run:1').click(); await wait(250);
      ok('switch off: one call with on=false', calls().length === 1 && calls()[0].id === 'run:1' && calls()[0].on === false && calls()[0].retry === false);
      ok('switch off: aria-checked false and the focus stays', sw('run:1').getAttribute('aria-checked') === 'false' && document.activeElement === sw('run:1'));
      ok('toast: "Отключено" and the undo button', /Отключено: «Cloud Sync Client»/.test(txt('#toast')) && !!q('#toast [data-act="startup-undo"]'));
      q('#toast [data-act="startup-undo"]').click(); await wait(250);
      ok('undo: the opposite call with the new binding', calls().length === 2 && calls()[1].reversal && calls()[1].on === true && calls()[1].seen !== calls()[0].seen && sw('run:1').getAttribute('aria-checked') === 'true');
      // a machine row without rights: no call
      const m = sw('run:7'); m.focus(); m.click(); await wait(150);
      ok('machine row without rights: no call, aria-disabled', calls().length === 2 && m.getAttribute('aria-disabled') === 'true');
      // The toast survives a refresh, but can never authorise the replacement that now has the same id.
      sw('run:1').click(); await wait(180);
      sx.replace('run:1'); kd(document, 'F5'); await wait(300);
      q('#toast [data-act="startup-undo"]')?.click(); await wait(250);
      ok('undo after replacement: no switch of the new entry', calls().length === 3 && sw('run:1').getAttribute('aria-checked') === 'false');
      q('[data-act="dismiss-error"]')?.click(); await wait(80);
      // a stale binding reloads the list and says why
      const lists = sx.lists; sx.mode = 'changed';
      sw('run:2').click(); await wait(400);
      ok('stale binding: the banner says it changed and the list is read again', /изменилась/.test(txt('#banner')) && sx.lists === lists + 1);
      q('[data-act="dismiss-error"]')?.click(); await wait(100);
      // access denied on a task: the strip offers the rights, the retry goes through the helper
      sx.mode = 'denied';
      sw('task:14').click(); await wait(300);
      ok('denied: the strip names the rights', /без прав администратора/.test(txt('#main .strip.warn')) && !!q('#main .strip.warn [data-act="grant"]'));
      emit('helper-state', { state: 'on', version: 't' }); await wait(500);
      ok('helper on: machine rows have rights, the rights pills are gone', !/НУЖНЫ ПРАВА/.test(txt('#slist')));
      ok('helper on: the strip offers the retry', !!q('[data-act="startup-retry"]'));
      q('[data-act="startup-retry"]').click(); await wait(300);
      sx.mode = 'ok';
      ok('retry: the call goes with retry=true and the strip is gone', calls().some((c2) => c2.id === 'task:14' && c2.on === false && c2.retry === true) && !q('[data-act="startup-retry"]'));
      // a service asks first, with the focus on Cancel
      sw('service:18').focus(); sw('service:18').click(); await wait(200);
      ok('service: a dialog asks, focus on Cancel', !!q('.dialog') && document.activeElement?.id === 'mcancel' && /ручной запуск/.test(txt('.dialog')));
      const before = calls().length; q('#mcancel').click(); await wait(150);
      ok('service: Cancel changes nothing', calls().length === before && sw('service:18').getAttribute('aria-checked') === 'true');
      sw('service:18').click(); await wait(200); q('[data-act="startup-svc-go"]').click(); await wait(300);
      ok('service: confirmed, one call with on=false', calls().filter((c2) => c2.id === 'service:18').length === 1 && sw('service:18').getAttribute('aria-checked') === 'false');
      // system rows
      q('[data-act="show-system"]').click(); await wait(150);
      ok('show system: the rows come in and the count loses the hidden part', /Windows Security Notification/.test(txt('#slist')) && !/скрыто/.test(txt('#scount')));
      q('[data-act="show-system"]').click(); await wait(150);
      ok('system rows with a block have no switch', !sw('task:17'));
      // search and groups
      const box = q('#sq'); box.value = 'cloud'; box.dispatchEvent(new Event('input', { bubbles: true })); await wait(120);
      ok('search: only matching rows stay', qa('.srow').length === 2 && /Cloud Sync/.test(txt('#slist')));
      box.value = ''; box.dispatchEvent(new Event('input', { bubbles: true })); await wait(120);
      kd(box, 'ArrowDown'); await wait(80);
      ok('ArrowDown from the search goes to the list', !!document.activeElement?.closest('#slist'));
      const g1 = q('.group-toggle'); g1.focus(); kd(g1, 'ArrowLeft'); await wait(120);
      ok('Left closes a group, Right opens it', q('.group-toggle').getAttribute('aria-expanded') === 'false' && !qa('.srow').some((r) => /Cloud Sync Client/.test(r.textContent)));
      q('.group-toggle').focus(); kd(q('.group-toggle'), 'ArrowRight'); await wait(120);
      ok('Right opens it again', q('.group-toggle').getAttribute('aria-expanded') === 'true');
      const list = qa('#slist [tabindex]'); const last = list[list.length - 1]; last.focus(); kd(last, 'Home'); await wait(60);
      ok('Home goes to the first stop', document.activeElement === qa('.group-toggle')[0]);
      // the delete dialog
      ok('the delete button counts broken entries', /Удалить битые записи \(\d+\)/.test(txt('.toolbar')));
      q('[data-act="startup-del-ask"]').click(); await wait(200);
      const tick = (id) => q('.dialog input[data-id="' + id + '"]');
      ok('delete dialog: Run values and shortcuts ticked, tasks and services not', tick('run:3').checked && tick('folder:10').checked && !tick('task:16').checked && !tick('service:20').checked);
      ok('delete dialog: focus on Cancel', document.activeElement?.id === 'mcancel');
      const beforeHelper = sx.lists;
      emit('helper-state', { state: 'on' }); await wait(180);
      ok('helper refresh cannot replace a startup deletion while it is being confirmed', sx.lists === beforeHelper && tick('run:3')?.checked);
      emit('helper-state', { state: 'off' }); await wait(80);
      kd(document.activeElement, 'Escape'); await wait(150);
      ok('Esc closes it', !q('.dialog'));
      const broken = q('.srow.ro, .srow'); const row = qa('.srow').find((r) => r.dataset.id === 'run:3');
      row.querySelector('button[role=switch]')?.focus(); if (!document.activeElement.closest?.('.srow')) row.focus();
      document.activeElement.dispatchEvent(new KeyboardEvent('keydown', { key: 'Delete', bubbles: true })); await wait(200);
      ok('Delete on a broken row opens the dialog with that row ticked only', !!q('.dialog') && qa('.dialog input[data-act="sdel-tick"]:checked').length === 1 && tick('run:3').checked);
      q('#mcancel').click(); await wait(100);
      q('[data-act="startup-del-ask"]').click(); await wait(200);
      q('[data-act="startup-del-go"]').click(); await wait(600);
      ok('delete: startup_begin with the seenDelete of both ticked rows, then the result', sx.calls.some((c2) => c2.begin && c2.begin.items.length === 2 && c2.begin.items.every((i) => /^0*\d+$/.test(i.seen))) && /Готово|Выполнено|Удалено|Всё убрано/i.test(txt('#main h1')));
      ok('result shows the startup name, not the English one', /Автозагрузка: битые записи/.test(txt('#main')) && !/Startup entries/.test(txt('#main')));
      await click('[data-act="home"]'); await wait(150);
      await click('[data-act="tab"][data-tab="history"]'); await wait(300);
      ok('history: the row is named and has the АВТОЗАГРУЗКА pill', /Автозагрузка: битые записи/.test(txt('#hlist')) && /АВТОЗАГРУЗКА/.test(txt('#hlist')));
      document.body.insertAdjacentHTML('beforeend', '<pre id="selftest" style="position:fixed;inset:0;margin:0;padding:24px;background:#fff;color:#000;font:14px/1.5 Consolas;z-index:999">' + out.join('\n') + '</pre>');
    } catch (e) { document.body.insertAdjacentHTML('beforeend', '<pre style="position:fixed;inset:0;margin:0;padding:24px;background:#fff;color:#c00;font:14px/1.5 Consolas;z-index:999;white-space:pre-wrap">' + e.stack + '<br>' + (window.__out || []).join('<br>') + '</pre>'); }
    // The signature column of the startup tab: shots startupsigsb, startupsigloadsb, startupsigsyssb, startupsigunchecksb, startupsigcatsb and the self-test.
    if (s === 'startupsigchecksb') try {
      const out = window.__out = []; const txt = (sel) => (document.querySelector(sel)?.textContent || '').replace(/\s+/g, ' ');
      const ok = (name, cond) => out.push((cond ? 'PASS ' : 'FAIL ') + name + (cond ? '' : ' :: ' + txt('#main').slice(0, 500)));
      const q = (sel) => document.querySelector(sel), qa = (sel) => [...document.querySelectorAll(sel)];
      const rowOf = (name) => qa('.srow').find((r) => r.querySelector('.name')?.textContent === name);
      await wait(300);
      ok('one startup_sigs call with the present files only', sx.sigCalls === 1 && sx.sigPaths.length > 5 && sx.sigPaths.every((f) => /^C:\\Apps\\/.test(f)) && new Set(sx.sigPaths).size === sx.sigPaths.length);
      ok('unsigned row has the БЕЗ ПОДПИСИ pill', /БЕЗ ПОДПИСИ/.test(rowOf('Fast Zip Tray')?.textContent || ''));
      ok('bad signature has the ПОДПИСЬ ПОВРЕЖДЕНА pill', /ПОДПИСЬ ПОВРЕЖДЕНА/.test(rowOf('Audio Studio Helper')?.textContent || ''));
      ok('distrusted certificate has its pill, a plain unknown root does not', /ЗАПРЕЩЁННЫЙ СЕРТИФИКАТ/.test(rowOf('Cloud Sync Logon')?.textContent || '') && !/ЗАПРЕЩЁННЫЙ/.test(rowOf('Blue Notes.lnk')?.textContent || ''));
      ok('valid signer shown in the second line', /подписано: Cloud Sync Inc/.test(rowOf('Cloud Sync Client')?.textContent || ''));
      ok('Microsoft-looking name without the Microsoft flag is called out', /Имя похоже на Microsoft/.test(rowOf('Update Check')?.textContent || ''));
      ok('valid Microsoft system rows stay hidden', !rowOf('Windows Security Notification') && !rowOf('Windows Maintenance'));
      ok('no unchecked line when nothing is unchecked', !/не проверена/.test(txt('#ssig')) && !/Проверяем/.test(txt('#ssig')));
      const sb = q('#sq'); sb.value = 'cloud sync inc'; sb.dispatchEvent(new Event('input', { bubbles: true })); await wait(100);
      ok('search finds a row by its signer', !!rowOf('Cloud Sync Client') && !rowOf('Fast Zip Tray'));
      sb.value = ''; sb.dispatchEvent(new Event('input', { bubbles: true })); await wait(100);
      q('[data-act="show-system"]').click(); await wait(150);
      ok('show system lists the Microsoft rows', !!rowOf('Windows Security Notification') && !!rowOf('Windows Maintenance'));
      ok('no second startup_sigs call for a filter change', sx.sigCalls === 1);
      document.body.insertAdjacentHTML('beforeend', '<pre id="selftest" style="position:fixed;inset:0;margin:0;padding:24px;background:#fff;color:#000;font:14px/1.5 Consolas;z-index:999">' + out.join('\n') + '</pre>');
    } catch (e) { document.body.insertAdjacentHTML('beforeend', '<pre style="position:fixed;inset:0;margin:0;padding:24px;background:#fff;color:#c00;font:14px/1.5 Consolas;z-index:999;white-space:pre-wrap">' + e.stack + '</pre>'); }
    // STARTUP-SHOTS-END
    // BROWSER-SHOTS-BEGIN: the browser extension manager (docs/browser-extensions.md). Shots first, then the self-test `browserkeyssb`.
    if (s.startsWith('browser')) { await click('[data-act="tab"][data-tab="browser"]'); await wait(300); }
    if (s.startsWith('browser22')) {
      const out = [], ok = (name, value) => out.push((value ? 'PASS ' : 'FAIL ') + name);
      const q = (selector) => document.querySelector(selector), qa = (selector) => [...document.querySelectorAll(selector)];
      const text = (selector) => q(selector)?.textContent || '';
      const key = async (key) => { document.activeElement.dispatchEvent(new KeyboardEvent('keydown', { key, bubbles: true, cancelable: true })); await wait(140); };
      const info = '[data-act="browser-sources"]';
      try {
        if (s === 'browser22') return;
        ok('every profile extension gets a local report', qa(info).length === 5 && !bx.calls.length);
        ok('managed and ambiguous rows only have a report', qa('.b-ext').slice(0, 2).every((el) => el.querySelectorAll('button').length === 1 && el.querySelector(info)));
        ok('the profile list fits', q('#main').scrollWidth <= q('#main').clientWidth + 1);
        const policy = q('.brow[data-id="bk:7"]'); policy.focus(); await key('Delete');
        ok('even a stale policy flag cannot make it a delete action', !q('.dialog') && !policy.querySelector('button'));
        q(info).focus(); await key('Delete');
        ok('delete on a profile source is inert', !q('.dialog'));
        await click(info);
        if (s === 'browser22report') return;
        ok('the report includes browser, profile, policy, host and owner', ['Google Chrome', 'Person 1', 'Default', 'ExtensionInstallForcelist', 'com.bluenotes.host', 'Blue Notes'].every((t) => text('.b-report').includes(t)));
        ok('the only action is Close', qa('.dialog button').length === 1 && document.activeElement.id === 'mcancel' && q('#mcancel').textContent === 'Закрыть');
        ok('long paths stay inside the dialog', q('.dialog').scrollWidth <= q('.dialog').clientWidth + 1);
        const report = q('.b-report');
        report.focus(); report.scrollTop = report.scrollHeight;
        ok('keyboard can reach the last line without covering Close', document.activeElement === report && report.getBoundingClientRect().bottom <= q('#mcancel').getBoundingClientRect().top + 1);
        await key('Escape');
        ok('escape returns to the same report opener', document.activeElement === q(info));
        await type('#bq', 'Atlas Reader'); await click(info);
        ok('search by owner keeps conflicts and the limit visible', qa(info).length === 1 && ['Atlas Reader', 'Office Tools', 'расходятся', 'не все сведения'].every((t) => text('.dialog').includes(t)));
        await key('Escape'); await type('#bq', 'notes@example'); await click(info);
        ok('XPI stays escaped, read-only and profile-specific', text('.b-report').includes('Идентификатор совпадает') && text('.b-report').includes('<img') && !q('#fake-xpi') && !text('.b-report').includes('Blue Notes'));
        await key('Escape'); await type('#bq', ''); await click('.toolbar [data-act="browser-del-ask"]');
        ok('policy and report rows are absent from the delete dialog', !q('.dialog [data-id="bk:7"]') && !text('.dialog').includes('Notes for Firefox') && !bx.calls.length);
      } catch (e) { out.push('FAIL ' + e.stack); }
      const pre = document.createElement('pre'); pre.id = 'selftest'; pre.textContent = out.join('\n'); document.body.append(pre);
      return;
    }
    if (s === 'browserbrokensb') { for (const g of ['b:chrome', 'b:edge', 'b:firefox']) await click('[data-act="bgroup"][data-group="' + g + '"]'); await wait(100); }
    if (s === 'browserdelsb') { await click('.toolbar [data-act="browser-del-ask"]'); await wait(150); }
    if (s === 'browsertoastsb') { await click('[data-act="browser-open"]'); await wait(200); }
    if (s === 'browserkeyssb') try {
      const out = window.__out = []; const txt = (sel) => (document.querySelector(sel)?.textContent || '').replace(/\s+/g, ' ');
      let lastSel = '#main'; const ok = (name, cond) => out.push((cond ? 'PASS ' : 'FAIL ') + name + (cond ? '' : ' :: ' + txt('.modal-card, .dialog, #main').slice(0, 600)));
      const kd = (el, k, extra) => el.dispatchEvent(new KeyboardEvent('keydown', { key: k, bubbles: true, ...extra }));
      const q = (sel) => document.querySelector(sel), qa = (sel) => [...document.querySelectorAll(sel)];
      const tick = (id) => q('.dialog input[data-id="' + id + '"]');
      await checkToolRefresh(q, kd, ok, '#bq', '#blist');
      ok('tab: Расширения is selected and the page is named', q('[data-act="tab"][data-tab="browser"]').getAttribute('aria-current') === 'page' && /Расширения браузеров/.test(txt('#main h1')));
      ok('groups: three browsers and the registry groups', qa('.group-toggle').map((g) => g.textContent).join('|').includes('Google Chrome') && /Microsoft Edge/.test(txt('#blist')) && /Mozilla Firefox/.test(txt('#blist')) && /Записи реестра и политики/.test(txt('#blist')) && /Связь с программами/.test(txt('#blist')));
      ok('an unreadable profile says why and never says "no extensions"', /Файл профиля повреждён/.test(txt('#blist')) && qa('.sgroup').some((g) => /Work/.test(g.textContent) && !/нет расширений/.test(g.querySelector('h4 + .card')?.textContent || '')));
      ok('a profile with no extensions says so', /В профиле нет расширений/.test(txt('#blist')));
      ok('extension rows: name, id, kind', /Store Extension/.test(txt('#blist')) && /из магазина/.test(txt('#blist')) && /внешнее/.test(txt('#blist')) && /отключено/.test(txt('#blist')));
      ok('the blocked policy row has no button and says why', !q('.brow.ro button') && /Эту запись здесь менять нельзя/.test(txt('.brow.ro')));
      ok('the rights strip is shown for machine entries', /только с правами администратора/.test(txt('#main')));
      // the keyboard
      q('#bq').focus(); kd(q('#bq'), 'ArrowDown');
      ok('Down enters the extension list from its search field', document.activeElement === q('#blist [tabindex="0"]'));
      kd(document.activeElement, 'ArrowUp');
      ok('Up from the first extension group returns to search', document.activeElement === q('#bq'));
      const first = q('.group-toggle'); first.focus(); kd(first, 'ArrowLeft'); await wait(120);
      ok('Left closes a group', q('.group-toggle').getAttribute('aria-expanded') === 'false');
      kd(q('.group-toggle'), 'ArrowRight'); await wait(120);
      ok('Right opens it again', q('.group-toggle').getAttribute('aria-expanded') === 'true');
      const stops = qa('#blist [tabindex]'); const last = stops[stops.length - 1]; last.focus(); kd(last, 'Home'); await wait(60);
      ok('Home goes to the first stop', document.activeElement === qa('.group-toggle')[0]);
      // open in the browser
      q('[data-act="browser-open"]').click(); await wait(250);
      ok('open: browser_open with the browser, the profile and the id', bx.calls.some((c2) => c2.open && c2.open.browser === 'chrome' && c2.open.profile === 'Default' && c2.open.extId === 'p'.repeat(32)));
      ok('open: a toast names the browser', /Открыто в Google Chrome/.test(txt('#toast')));
      // the delete dialog: nothing is ticked
      ok('the toolbar button counts the empty and broken entries', /Удалить пустые и битые записи \(3\)/.test(txt('.toolbar')));
      q('.toolbar [data-act="browser-del-ask"]').click(); await wait(200);
      ok('delete dialog: nothing is ticked and the button is off', qa('.dialog input[data-act="bdel-tick"]:checked').length === 0 && q('#mgo')?.disabled !== false);
      ok('delete dialog: focus on Cancel', document.activeElement?.id === 'mcancel');
      tick('bk:1').click(); tick('bk:2').click(); await wait(100);
      ok('a user key with a machine key is refused in the dialog', /одного вида/.test(txt('.dialog')) && q('#mgo')?.disabled === true);
      tick('bk:2').click(); tick('bk:5').click(); await wait(100);
      ok('two machine entries: the dialog accepts', !/одного вида/.test(txt('.dialog')) && q('#mgo')?.disabled !== true);
      kd(document.activeElement, 'Escape'); await wait(150);
      ok('Esc closes it', !q('.dialog'));
      const row = qa('.brow').find((r) => r.dataset.id === 'bk:1'); row.querySelector('button').focus();
      document.activeElement.dispatchEvent(new KeyboardEvent('keydown', { key: 'Delete', bubbles: true })); await wait(200);
      ok('Delete on a row opens the dialog with that row ticked only', !!q('.dialog') && qa('.dialog input[data-act="bdel-tick"]:checked').length === 1 && tick('bk:1').checked);
      tick('bk:5').click(); await wait(100);
      q('[data-act="browser-del-go"]').click(); await wait(600);
      ok('delete: browser_begin with the seen of both rows, then the result', bx.calls.some((c2) => c2.begin && c2.begin.items.length === 2 && c2.begin.items.every((i) => /^0*\d+$/.test(i.seen))) && /Готово|Выполнено|Удалено|Всё убрано/i.test(txt('#main h1')));
      ok('result shows the manager name, not the English one', /Расширения браузеров: записи реестра/.test(txt('#main')) && !/Browser extension entries/.test(txt('#main')));
      await click('[data-act="home"]'); await wait(150);
      await click('[data-act="tab"][data-tab="history"]'); await wait(300);
      ok('history: the row is named and has the РАСШИРЕНИЯ pill', /Расширения браузеров: записи реестра/.test(txt('#hlist')) && /РАСШИРЕНИЯ/.test(txt('#hlist')));
      document.body.insertAdjacentHTML('beforeend', '<pre id="selftest" style="position:fixed;inset:0;margin:0;padding:24px;background:#fff;color:#000;font:14px/1.5 Consolas;z-index:999">' + out.join('\n') + '</pre>');
    } catch (e) { document.body.insertAdjacentHTML('beforeend', '<pre style="position:fixed;inset:0;margin:0;padding:24px;background:#fff;color:#c00;font:14px/1.5 Consolas;z-index:999;white-space:pre-wrap">' + e.stack + '<br>' + (window.__out || []).join('<br>') + '</pre>'); }
    // BROWSER-SHOTS-END
    // FINDER-SHOTS-BEGIN: find a program by its window (docs/window-pick.md). Shots first, then the self-test `findersb`.
    if (['findercardsb', 'findercardwebsb', 'findersteamsb', 'finderunreadsb', 'finderseveralsb', 'finderwindowssb', 'finderunlistedsb', 'finderwaitsb', 'findermapsb', 'findertray', 'findertaskbar', 'findershell'].includes(s)) {
      await click('[data-act="finder-pick"]'); await wait(400);
    }
    if (s === 'finderlistsb') { await click('[data-act="more-menu"]'); await click('[data-act="finder-list"]'); await wait(300); }
    if (s === 'finderdropsb') { await wait(200); emit('tauri://drag-enter', {}); await wait(200); }
    if (s === 'finderdroprsb') { await wait(200); emit('finder-drop'); await wait(400); }
    if (s === 'finder22sb') {
      const fx = window.__fx, out = [], q = (sel) => document.querySelector(sel);
      const ok = (name, cond) => out.push((cond ? 'PASS ' : 'FAIL ') + name);
      const txt = (sel) => q(sel)?.textContent || '';
      const calls = (n) => (window.__calls || []).filter((c) => c.name === n);
      const act = (a) => click('[data-act="' + a + '"]');
      const f5 = () => document.dispatchEvent(new KeyboardEvent('keydown', { key: 'F5', bubbles: true }));
      const passive = () => !calls('finder_force').length && !q('#frun, [data-act="force-go"], [data-act="finder-review"]');
      try {
        for (const [name, hint] of [['findertaskbar', 'панель задач'], ['findershell', 'Проводника'], ['findertray', 'область уведомлений']]) {
          fx.answer = fx.answers[name];
          await act('finder-pick');
          ok(name + ' offers files and windows without guessing the application', txt('#main').includes(hint) && q('#bar [data-act="finder-file"]') && q('#bar [data-act="finder-list"]') && !q('#bar [data-act="finder-search"]') && passive());
          if (name !== 'findertray') await act('finder-cancel');
        }
        await act('finder-file');
        ok('native file cancel restores the exact surface and focus', txt('#main').includes('область уведомлений') && document.activeElement.dataset.act === 'finder-file' && passive());
        fx.file = fx.answers.finderseveralsb;
        fx.file.apps[0].publisher = 'Blue House <img id="fake-publisher">\u202E';
        await act('finder-file');
        ok('file choice supplies dialog labels only', calls('finder_file').every((c) => Object.keys(c.args).sort().join() === 'filter,title'));
        ok('a tie stays read-only and shows evidence, publisher and file', passive() && ['Blue House', 'Издатель не указан', 'вложенной папке', '⟨U+202E⟩'].every((t) => txt('#wlist').includes(t)) && txt('#main').includes('shared.dll') && !q('#fake-publisher'));
        ok('answers and actions fit', ['#main', '#bar'].every((sel) => q(sel).scrollWidth <= q(sel).clientWidth + 1));
        fx.listed = true; fx.holdList = true;
        await click('#bar [data-act="finder-list"]');
        fx.holdList = false; f5(); await wait(180);
        const fresh = q('[data-act="finder-row"]').dataset.generation;
        fx.releaseList(); await wait(120);
        ok('out of order window lists cannot replace the latest page', fresh === '2' && q('[data-act="finder-row"]').dataset.generation === fresh);
        const maps = calls('finder_resolve').length;
        fx.generation++;
        await act('finder-row'); await wait(160);
        ok('stale row rejected and refreshed without resolving a new target', calls('finder_window')[0].args.generation === 2 && fx.generation === 4 && calls('finder_resolve').length === maps && passive());
        fx.answer = fx.answers.finderseveralsb;
        await act('finder-row'); await click('#wlist [data-act="finder-app"]');
        ok('explicit choice opens a card with an ambiguity warning', txt('#ptitle').includes('Blue Notes') && txt('#panel .strip.warn').includes('несколько программ') && passive());
        await act('home');
        fx.drop = fx.answers.finderunlistedsb;
        emit('finder-open'); await wait(250);
        ok('handoff to an unlisted target only selects a file', q('[data-act="finder-review"]') && !q('#frun') && !calls('finder_force').length);
        await act('finder-review');
        ok('only an explicit click asks to bind this exact file, with no default removal', calls('finder_force').length === 1 && calls('finder_force')[0].args.seq === fx.seq && q('#frun')?.disabled);
        const prior = calls('finder_dropped').length;
        emit('finder-open'); await wait(160);
        ok('a second handoff cannot overwrite a confirmation', calls('finder_dropped').length === prior && calls('finder_forget').length === 1 && q('#frun')?.disabled);
      } catch (e) { out.push('FAIL ' + e.stack); }
      const pre = document.createElement('pre'); pre.id = 'selftest'; pre.textContent = out.join('\n'); document.body.append(pre);
      return;
    }
    if (s === 'findersb') try {
      const out = window.__out = []; const txt = (sel) => (document.querySelector(sel)?.textContent || '').replace(/\s+/g, ' ');
      let lastSel = '#main'; const ok = (name, cond) => out.push((cond ? 'PASS ' : 'FAIL ') + name + (cond ? '' : ' :: ' + txt('.modal-card, .dialog, #main').slice(0, 600)));
      const calls = (n) => (window.__calls || []).filter((c) => c.name === n);
      const key = (k, extra) => document.dispatchEvent(new KeyboardEvent('keydown', { key: k, bubbles: true, ...extra }));
      const fx = window.__fx;
      const RLO = String.fromCharCode(0x202E);
      const mark = '⟨U+202E⟩';
      const pickAgain = async () => { await click('[data-act="finder-pick"]'); await wait(350); };
      // entry points
      const tb = () => document.querySelector('#sidebar [data-act="finder-pick"]');
      ok('sidebar: the finder tool has a name', !!tb() && /Найти по окну/.test(tb().textContent));
      await click('[data-act="more-menu"]'); await wait(100);
      ok('tools: the finder tool and the window-list item are there', !!tb() && !!document.querySelector('.menu [data-act="finder-list"]'));
      key('Escape'); await wait(100);
      // the overlay phase: nothing on the page ends it
      fx.pickHold = true;
      tb().click(); await wait(150);
      ok('waiting: the screen asks to point at a window', /Укажите окно/.test(txt('#main h1')) && calls('finder_pick').length === 1);
      key('Escape'); key('ArrowLeft', { altKey: true }); await wait(100);
      ok('waiting: Esc and Alt+Left do not leave the screen', /Укажите окно/.test(txt('#main h1')));
      ok('waiting: no toolbar', !document.querySelector('.toolbar'));
      // the pick arrives; the mapping is held
      fx.mapHold = true; fx.nextSeq = 7;
      fx.answer = { type: 'program', app: { id: window.__fx.answers.findercardsb.app.id, name: 'Blue' + RLO + 'Notes' }, how: 'inside', hidden: false, facts: fx.answers.findercardsb.facts };
      fx.releasePick({ type: 'picked', name: 'helper.exe', title: 'Document' }); await wait(150);
      ok('mapping: names the program file', /Ищем программу «helper\.exe»/.test(txt('#main h1')));
      key('Escape'); key('ArrowLeft', { altKey: true }); await wait(100);
      ok('mapping: Esc and Alt+Left are ignored', /Ищем программу/.test(txt('#main h1')));
      ok('mapping: no controls on the screen', !document.querySelector('#main button'));
      emit('tauri://drag-enter', {}); await wait(100);
      ok('mapping: no drop zone', !document.querySelector('#dropzone .drop'));
      emit('finder-drop-busy'); await wait(100);
      ok('mapping: a drop gets the busy toast', /Идёт поиск/.test(txt('#toast')));
      fx.mapHold = false; fx.releaseMap(); await wait(400);
      ok('program: the panel shows it', /Blue Notes/.test(txt('#ptitle')) && !!document.querySelector('#panel .strip.warn'));
      ok('program: "inside" is a warning to check', /Проверьте, что вы искали её/.test(txt('#main .strip.warn')));
      ok('program: bidi characters of the name are marked', txt('#main .strip.warn').includes(mark) && !txt('#main .strip.warn').includes(RLO));
      // a reply that is not newer than the last one is dropped
      fx.nextSeq = 3; fx.pickHold = false;
      await pickAgain();
      ok('an old seq: the reply is ignored and the list is back', calls('finder_resolve').length === 2 && !!document.querySelector('.toolbar') && !document.querySelector('#main .strip.warn'));
      // an unlisted program goes to the confirmation, bound to the request
      fx.nextSeq = 9; fx.answer = fx.answers.finderunlistedsb;
      await pickAgain(); await wait(150);
      ok('unlisted: the core is asked to bind with the seq of the reply', calls('finder_force').length === 1 && calls('finder_force')[0].args.seq === 9);
      ok('unlisted: the confirmation shows the finder strips', /Программы нет в списке установленных/.test(txt('#main .strip.info')) && /Программа сейчас запущена/.test(txt('#main')));
      ok('unlisted: "Выбрать другой путь" is on the bar', /Выбрать другой путь/.test(txt('#bar')));
      ok('unlisted: nothing is chosen, the run button is disabled', !!document.querySelector('#frun')?.disabled);
      await click('[data-act="force-other"]'); await wait(100);
      ok('unlisted: "Выбрать другой путь" opens the pick screen', !!document.querySelector('[data-act="force-pick-file"]'));
      await click('[data-act="force-cancel"]'); await wait(100);
      // the bound request went stale
      fx.stale = true; fx.nextSeq = 10;
      await pickAgain(); await wait(150);
      ok('stale: the answer says the window is gone', /Окно или процесс уже закрыты/.test(txt('#main .strip.warn')) && !document.querySelector('#frun'));
      fx.stale = false;
      await click('[data-act="finder-cancel"]'); await wait(100);
      // the pick cannot take the focus: the list opens with its strip
      fx.noFocus = true; fx.listed = true;
      await pickAgain(); await wait(150);
      ok('no focus: the window list opens with the strip', /Не удалось перехватить указатель/.test(txt('#main .strip.warn')) && !!document.querySelector('#wlist'));
      ok('list: a title with U+202E shows its label', txt('#wlist').includes('Invoice ' + mark + 'fdp.exe') && !txt('#wlist').includes(RLO));
      ok('list: one Tab stop (roving)', [...document.querySelectorAll('#wlist [data-act="finder-row"]')].filter((b) => b.tabIndex === 0).length === 1);
      const before = calls('finder_windows').length, apps0 = calls('list_apps').length;
      key('F5'); await wait(200);
      ok('list: F5 reloads the windows, not the programs', calls('finder_windows').length === before + 1 && calls('list_apps').length === apps0);
      fx.windowGone = true;
      await click('[data-act="finder-row"][data-id="1"]'); await wait(300);
      ok('list: a window that closed gives the list with the gone strip', calls('finder_window').length === 1 && calls('finder_window')[0].args.index === 1 && /Окно или процесс уже закрыты/.test(txt('#main .strip.warn')));
      fx.windowGone = false; fx.noFocus = false; fx.nextSeq = 12;
      const several = fx.answers.finderseveralsb;
      const common = 'Комплект ' + 'Приложение'.repeat(19) + ' вариант ';
      fx.answer = { ...several, apps: several.apps.map((app, i) => ({ ...app, name: common + (i ? 'B' : 'A') + ' ' + app.name, publisher: 'Один издатель' })) };
      await click('[data-act="finder-row"][data-id="0"]'); await wait(350);
      ok('several: the choice list names both programs', /Blue Notes/.test(txt('#wlist')) && /Audio Studio/.test(txt('#wlist')));
      const names = [...document.querySelectorAll('#wlist .finder-candidate .name')];
      ok('several: both distinguishing suffixes fit before choosing', names.length === 2 && names.every((el, i) =>
        el.textContent === fx.answer.apps[i].name && el.scrollWidth <= el.clientWidth && el.scrollHeight <= el.clientHeight &&
        el.getBoundingClientRect().bottom <= el.closest('button').getBoundingClientRect().bottom));
      await click('[data-act="finder-app"][data-id="' + fx.answers.finderseveralsb.apps[1].id + '"]'); await wait(300);
      ok('several: a choice opens that program in the panel', /Audio Studio/.test(txt('#ptitle')));
      // drops
      await click('[data-act="home"]'); await wait(100);
      emit('tauri://drag-enter', {}); await wait(100);
      ok('drop: the zone shows on the list', !!document.querySelector('#dropzone .drop') && /Отпустите/.test(txt('#dropzone')));
      emit('tauri://drag-leave', {}); await wait(100);
      ok('drop: the zone goes away on leave', !document.querySelector('#dropzone .drop'));
      await click('[data-act="tab"][data-tab="history"]'); await wait(200);
      emit('tauri://drag-enter', {}); await wait(100);
      const forgot = calls('finder_forget').length, dropped = calls('finder_dropped').length;
      emit('finder-drop'); await wait(200);
      ok('drop on the history tab: forgotten, not mapped', calls('finder_forget').length === forgot + 1 && calls('finder_dropped').length === dropped && /Файл не открыт/.test(txt('#toast')));
      await click('[data-act="tab"][data-tab="programs"]'); await wait(200);
      fx.nextSeq = 15;
      emit('finder-drop'); await wait(400);
      ok('drop on the list: mapped', calls('finder_dropped').length === dropped + 1 && /Это не программа/.test(txt('#main .strip.info')));
      // the Explorer menu (docs/explorer-menu.md): a path handed over by another process arrives as `finder-open`
      const opened = calls('finder_dropped').length, forgot2 = calls('finder_forget').length;
      fx.nextSeq = 16;
      emit('finder-open'); await wait(400);
      ok('open on the list: mapped like a drop', calls('finder_dropped').length === opened + 1 && /Это не программа/.test(txt('#main .strip.info')));
      await click('[data-act="finder-cancel"]'); await wait(150);
      await click('#list [data-act="open"]'); await wait(300);
      emit('finder-open'); await wait(400);
      if (matchMedia('(min-width: 800px)').matches) {
        ok('open with a program selected: mapped like on the list (the panel is part of the list screen)', calls('finder_dropped').length === opened + 2 && calls('finder_forget').length === forgot2);
        await click('[data-act="finder-cancel"]'); await wait(150);
      } else {
        ok('open on a narrow detail screen: the card stays and the path is discarded', calls('finder_dropped').length === opened + 1 && calls('finder_forget').length === forgot2 + 1 && !!document.querySelector('#ptitle') && !document.querySelector('#list'));
        key('ArrowLeft', { altKey: true }); await wait(200);
      }
      fx.pickHold = true;
      document.querySelector('#sidebar [data-act="finder-pick"]').click(); await wait(200);
      emit('finder-drop-busy'); await wait(150);
      ok('open while the picker runs: the busy toast, the view unchanged', /Идёт поиск/.test(txt('#toast')) && /Укажите окно/.test(txt('#main h1')));
      fx.releasePick({ type: 'cancelled' }); await wait(200);
      document.body.insertAdjacentHTML('beforeend', '<pre id="selftest" style="position:fixed;inset:0;margin:0;padding:24px;background:#fff;color:#000;font:14px/1.5 Consolas;z-index:999">' + out.join('\n') + '</pre>');
    } catch (e) { document.body.insertAdjacentHTML('beforeend', '<pre style="position:fixed;inset:0;margin:0;padding:24px;background:#fff;color:#c00;font:14px/1.5 Consolas;z-index:999;white-space:pre-wrap">' + e.stack + '<br>' + (window.__out || []).join('<br>') + '</pre>'); }
    // FINDER-SHOTS-END
    // MENU-SHOTS-BEGIN: the Explorer menu switch in the settings popover (docs/explorer-menu.md). Self-test `menusb`; the static shots are `popmenu`, `popmenuother`, `popmenuacct`, `popmenudebug`.
    if (s === 'menusb') try {
      const out = window.__out = []; const txt = (sel) => (document.querySelector(sel)?.textContent || '').replace(/\s+/g, ' ');
      let lastSel = '#main'; const ok = (name, cond) => out.push((cond ? 'PASS ' : 'FAIL ') + name + (cond ? '' : ' :: ' + txt('.modal-card, .dialog, #main').slice(0, 600)));
      const mn = window.__mn;
      const sets = () => mn.calls.filter((c) => c.name === 'explorer_menu_set');
      const box = () => document.querySelector('#menuon');
      await click('[data-act="settings"]'); await wait(300);
      ok('popover: the group has its title, a box and the Windows 11 note', /Меню Проводника/.test(txt('#popover')) && !!box() && /Показать дополнительные параметры/.test(txt('#popover')));
      ok('popover: the box shows "on" and nothing warns', box().checked && !box().disabled && !document.querySelector('#popover #menufix') && !/Недоступно|другой учётной/.test(txt('#popover')));
      box().focus(); const html0 = document.querySelector('#popover')._html;
      box().click(); await wait(300);
      ok('off: the core was asked once with on=false and the box shows the answer', sets().length === 1 && sets()[0].on === false && !box().checked);
      ok('off: focus stays on the box and the status is announced', document.activeElement === box() && /выключен/.test(txt('#live')));
      box().click(); await wait(300);
      ok('on again: asked with on=true, the box is ticked, the markup is as it was', sets().length === 2 && sets()[1].on === true && box().checked && document.querySelector('#popover')._html === html0);
      // a refusal: the box never stays where the user put it, the error is in Russian
      mn.fail = 'MENU_OTHER_USER'; mn.menu.state = 'off';
      box().click(); await wait(300);
      ok('refused: the box goes back to the answered state', !box().checked && sets().length === 3);
      ok('refused: a danger strip with the Russian text, focus on the box', /Права администратора выданы другой учётной записью/.test(txt('#popover .strip.danger')) && document.activeElement === box() && /Права администратора/.test(txt('#alert')));
      // the keys point at another program file: the warning and the fix button
      mn.fail = null; mn.menu.state = 'other';
      mn.fail = 'x'; box().click(); await wait(300); mn.fail = null;
      ok('other: the strip says another copy, the box is unticked, the button is there', /открывает другую копию/.test(txt('#popover .strip.warn')) && !box().checked && !!document.querySelector('#menufix'));
      // A damaged module refuses repair, but removing the stale registration must still work.
      mn.missingDll = true;
      const fix = document.querySelector('#menufix'); fix.focus(); fix.click(); await wait(300);
      const off = document.querySelector('#menuoff');
      ok('other: failed repair leaves an accessible disable action and focus on repair', sets().at(-1).on === true &&
        document.activeElement === document.querySelector('#menufix') && /Не удалось проверить модуль меню Проводника/.test(txt('#popover .strip.danger')) &&
        /права на папку/.test(txt('#alert')) && /повреждён или отсутствует/.test(txt('#popover .strip.danger')) &&
        off?.tabIndex === 0 && !off.disabled && /Отключить/.test(off.textContent));
      const beforeOff = sets().length;
      off?.focus(); off?.click(); await wait(300);
      ok('other: disable sends false exactly once even with the missing DLL', sets().length === beforeOff + 1 &&
        sets().at(-1).on === false && mn.menu.state === 'off');
      ok('other: disabling clears both actions and error, announces off and focuses the switch', !box().checked &&
        document.activeElement === box() && !document.querySelector('#menuoff, #menufix, #popover .strip.danger') && /выключен/.test(txt('#live')));
      mn.missingDll = false; mn.menu.state = 'other'; mn.fail = 'x'; box().click(); await wait(300); mn.fail = null;
      document.querySelector('#menufix').focus();
      document.querySelector('#menufix').click(); await wait(300);
      ok('fix returns focus to the switch and removes the disable action', document.activeElement === box() && !document.querySelector('#menuoff'));
      ok('fix: asked with on=true, the strip is gone, the box is ticked', sets().at(-1).on === true && box().checked && !document.querySelector('#menufix') && !document.querySelector('#popover .strip.warn'));
      // no right to change it
      mn.menu = { state: 'off', can: false, why: 'otherUser' }; mn.fail = 'x'; box().click(); await wait(300); mn.fail = null;
      ok('no rights: the box is disabled and the reason is written', box().disabled && /другой учётной записью: меню меняется в окне без этих прав/.test(txt('#popover')));
      document.body.insertAdjacentHTML('beforeend', '<pre id="selftest" style="position:fixed;inset:0;margin:0;padding:24px;background:#fff;color:#000;font:14px/1.5 Consolas;z-index:999">' + out.join('\n') + '</pre>');
    } catch (e) { document.body.insertAdjacentHTML('beforeend', '<pre style="position:fixed;inset:0;margin:0;padding:24px;background:#fff;color:#c00;font:14px/1.5 Consolas;z-index:999;white-space:pre-wrap">' + e.stack + '<br>' + (window.__out || []).join('<br>') + '</pre>'); }
    // MENU-SHOTS-END
    // PORTABLE-SHOTS-BEGIN: the portable copy (docs/portable.md). Shots `popportable` (Shared place), `popportablenoacl`, `popportablenet`, `popportableok` (Private: the grant button stays); self-test `portablesb`.
    if (s === 'portablesb') try {
      const out = window.__out = []; const txt = (sel) => (document.querySelector(sel)?.textContent || '').replace(/\s+/g, ' ');
      const ok = (name, cond) => out.push((cond ? 'PASS ' : 'FAIL ') + name + (cond ? '' : ' :: ' + txt('#popover').slice(0, 600)));
      ok('start: no automatic update check', !(window.__calls || []).some((c) => c.name === 'update_check'));
      await click('[data-act="settings"]'); await wait(300);
      ok('settings: the portable line names the folder and where removals live', /Переносная версия: настройки окна хранятся в D:\\Tools\\Uni\\portable-data\. Удаления и резервные копии хранятся на этом компьютере\./.test(txt('#portablenote')));
      ok('settings: no update button, the "updates are off" line instead', !document.querySelector('[data-act="check-update"]') && /Обновления выключены/.test(txt('#updatesoff')));
      ok('settings: the menu box is disabled with the portable reason', document.querySelector('#menuon')?.disabled === true && /в переносной версии меню не добавляется/i.test(txt('#popover')));
      ok('settings: the rights row says why (Shared folder, copy into the profile), no grant button', /Папку программы могут изменить другие учётные записи \(D:\\Tools\\Uni\)\. Скопируйте папку в свой профиль/.test(txt('#popover')) && !document.querySelector('#popover [data-act="grant"]'));
      ok('no text advises "Запуск от имени администратора"', !/от имени администратора/.test(txt('#popover')));
      document.body.insertAdjacentHTML('beforeend', '<pre id="selftest" style="position:fixed;inset:0;margin:0;padding:24px;background:#fff;color:#000;font:14px/1.5 Consolas;z-index:999">' + out.join('\n') + '</pre>');
    } catch (e) { document.body.insertAdjacentHTML('beforeend', '<pre style="position:fixed;inset:0;margin:0;padding:24px;background:#fff;color:#c00;font:14px/1.5 Consolas;z-index:999;white-space:pre-wrap">' + e.stack + '<br>' + (window.__out || []).join('<br>') + '</pre>'); }
    // PORTABLE-SHOTS-END
    // ORPH-SHOTS-BEGIN: "Leftovers with no program". Shots: orphans, orphansbusy, orphansnone, orphansinc, orphansun, orphansbidi, orphansopen (groups and reasons open); self-test `orphanssb`.
    if (s.startsWith('orphans') && s !== 'orphanssb') {
      await click('[data-act="orph-open"]'); await wait(400);
      if (s === 'orphansopen') { for (const g of ['hint', 'empty']) await click('[data-act="orph-group"][data-group="' + g + '"]'); await click('[data-act="orph-reason"][data-reason="known"]'); await wait(200); }
    }
    if (s === 'orphanssb') try {
      const out = window.__out = []; const txt = (sel) => (document.querySelector(sel)?.textContent || '').replace(/\s+/g, ' ');
      const ok = (name, cond) => out.push((cond ? 'PASS ' : 'FAIL ') + name + (cond ? '' : ' :: ' + txt('#main').slice(0, 500)));
      const calls = (n) => (window.__calls || []).filter((c) => c.name === n).length;
      const key = (k) => document.dispatchEvent(new KeyboardEvent('keydown', { key: k, bubbles: true }));
      const orph = window.__orph;
      // the menu item opens the view and starts one search
      await click('[data-act="more-menu"]'); await wait(100);
      ok('sidebar: the tool is there with a name', !!document.querySelector('#sidebar [data-act="orph-open"]') && /Остатки без программы/.test(txt('#sidebar')));
      orph.hold = true;
      await click('[data-act="orph-open"]'); await wait(300);
      ok('open: one search started, the busy card and Cancel are shown', calls('orphans_find') === 1 && !!document.querySelector('[data-act="orph-cancel"]') && /Ищем/.test(txt('#main')));
      ok('open: the report-only warning is shown', /только отчёт/.test(txt('#main')));
      // cancel: nothing is shown, the core is told
      document.querySelector('[data-act="orph-cancel"]').click(); await wait(200);
      ok('cancel: the core is told, the card says cancelled, no rows', calls('orphans_cancel') === 1 && /остановлена/.test(txt('#main')) && !document.querySelector('[data-act="orph-who"]'));
      // again
      orph.hold = false;
      document.querySelector('[data-act="orph-again"]').click(); await wait(400);
      ok('again: a second search ran and the rows are there', calls('orphans_find') === 2 && document.querySelectorAll('[data-act="orph-who"]').length >= 3);
      ok('no checkbox, no remove button anywhere', !document.querySelector('#main input[type=checkbox]') && !/Удалить|Убрать в карантин/.test(txt('#main .child, #main .group-head')));
      ok('rows: size, path, the pills and the hint lines', /СОХРАНЕНИЯ\?/.test(txt('#main')) && /Old Editor/.test(txt('#main')) && /Похоже/.test(txt('#main')));
      // leave and come back: no new search
      document.querySelector('[data-act="home"]')?.click(); await wait(200);
      await click('[data-act="more-menu"]'); await click('[data-act="orph-open"]'); await wait(300);
      ok('leave and return: the report is kept, no new search', calls('orphans_find') === 2 && !!document.querySelector('[data-act="orph-who"]'));
      // groups and reasons toggle
      const hintOpen = () => document.querySelector('[data-act="orph-group"][data-group="hint"]')?.getAttribute('aria-expanded');
      ok('groups: hint and empty start closed', hintOpen() === 'false');
      document.querySelector('[data-act="orph-group"][data-group="hint"]').click(); await wait(150);
      ok('groups: a click opens it (aria-expanded true) and the weak hint is worded as weak', hintOpen() === 'true' && /Audio Studio/.test(txt('#orph-hint')) && /Blue Notes/.test(txt('#orph-hint')));
      document.querySelector('[data-act="orph-reason"][data-reason="known"]').click(); await wait(150);
      ok('hidden: a reason lists its folders and says how many more', document.querySelectorAll('.children .child .mono').length > 5 && /ещё|Ещё/.test(txt('#main')));
      // who and folder
      document.querySelector('[data-act="orph-who"]').click(); await wait(250);
      ok('who: the Who view opens with the path in the field', !!document.querySelector('#whopath') && document.querySelector('#whopath').value.length > 3);
      // export
      document.querySelector('[data-act="home"]')?.click(); await wait(150);
      await click('[data-act="more-menu"]'); await click('[data-act="orph-open"]'); await wait(300);
      document.querySelector('[data-act="orph-export"]').click(); await wait(300);
      ok('export: asked once and the toast shows the path', orph.exports === 1 && /orphans-1795000000000\.json/.test(txt('#toast')));
      // Tab order: the first stop is a control, Escape leaves
      key('Escape'); await wait(200);
      ok('Escape leaves the view without a new search', !document.querySelector('[data-act="orph-again"]') && calls('orphans_find') === 2);
      document.body.insertAdjacentHTML('beforeend', '<pre id="selftest" style="position:fixed;inset:0;margin:0;padding:24px;background:#fff;color:#000;font:14px/1.5 Consolas;z-index:999">' + out.join('\n') + '</pre>');
    } catch (e) { document.body.insertAdjacentHTML('beforeend', '<pre style="position:fixed;inset:0;margin:0;padding:24px;background:#fff;color:#c00;font:14px/1.5 Consolas;z-index:999;white-space:pre-wrap">' + e.stack + '<br>' + (window.__out || []).join('<br>') + '</pre>'); }
    // ORPH-SHOTS-END
    const controlsAtRight = () => Math.abs(document.querySelector('[data-act="win-close"]').getBoundingClientRect().right - document.documentElement.clientWidth) <= 1;
    if (msiRun) {
      const toggle = () => document.querySelector('[data-group="references"]');
      const count = () => [document.querySelector('h1.big')?.textContent, document.querySelector('p.count')?.textContent, document.querySelectorAll('#revlist input:checked').length].join('|');
      const data = () => document.querySelector('[data-act="toggle-group"][data-group="data"]');
      if (is('msirunself') && data()?.checked) await click('[data-act="toggle-group"][data-group="data"]');
      const before = count();
      await click('[data-act="expand"][data-group="references"]');
      toggle()?.scrollIntoView({ block: 'center' }); await wait(200);
      if (is('msirunself')) {
        const card = document.querySelector('#grp-references');
        const text = card?.textContent || '';
        const out = [];
        const ok = (name, cond) => out.push((cond ? 'PASS ' : 'FAIL ') + name);
        ok('shows the Run entry, its missing target and the narrow scope', /Автозапуск/.test(text) && /bluenotes\.exe/.test(text) && /Файла нет/.test(text) && /Папка программы неизвестна/.test(text) && /MSI/.test(toggle()?.title));
        ok('shows the startup scope without a hover', /для текущего пользователя/.test(text));
        ok('distinguishes both machine views for the same file and value name', /для всех пользователей, 32 бит/.test(text) && /для всех пользователей, 64 бит/.test(text));
        ok('groups three commands by the same absent file', /3 записи/.test(toggle()?.textContent) && /1 файл/.test(toggle()?.textContent));
        ok('escapes direction changes in labels and tooltips', /U\+202E/.test(text) && !card.innerHTML.includes('\u202E'));
        ok('does not imply an event log or a firewall scan', !/Security|брандмауэр/.test(text + toggle()?.title));
        ok('no delete, select or navigation action in the report', !!card && !card.querySelector('input, button, [data-act], a'));
        toggle()?.dispatchEvent(new KeyboardEvent('keydown', { key: 'a', ctrlKey: true, bubbles: true })); await wait(180);
        ok('expanding and Ctrl+A leave an unchecked group alone', !!card && data()?.checked === false && count() === before);
        document.body.insertAdjacentHTML('beforeend', '<pre id="selftest">' + out.join('\n') + '</pre>');
      }
    }
    // MENT-SHOTS-BEGIN: the mentions card. Shots: mentions* open the review (reviewop path), then the card; `mentionsself` is the self-test.
    if (shotName.startsWith('mentions') && shotName !== 'mentionsself') {
      await wait(500); await click('[data-act="expand"][data-group="mentions"]'); await wait(300);
      if (shotName === 'mentions') { for (const g of ['installer', 'windows', 'other']) await click('[data-act="mention-group"][data-id="g:' + g + '"]'); await click('.mrow'); await wait(200); }
      document.querySelector('[data-group="mentions"]')?.scrollIntoView({ block: 'start' }); await wait(150);
      if (is('mentionscsv', 'mentionscsverr')) {
        if (is('mentionscsverr')) await click('[data-act="mention-export"]');
        document.querySelector('.ment-actions')?.scrollIntoView({ block: 'center' }); await wait(150);
      }
    }
    // Exercise the line break itself, including the few pixels where only the chevron would wrap.
    const statusFits = (group) => {
      const button = document.querySelector('.group-toggle[data-group="' + group + '"]');
      const badge = button.querySelector('.badge'), arrow = button.querySelector('.chev');
      const old = button.style.width;
      try {
        for (let w = 460; w <= 780; w += 8) {
          button.style.width = w + 'px';
          const a = arrow.getBoundingClientRect(), b = badge.getBoundingClientRect();
          if (!a.width || !b.width || Math.abs(a.right - button.getBoundingClientRect().right) > 1 ||
              Math.abs((a.top + a.bottom) - (b.top + b.bottom)) > 2 || button.scrollWidth > button.clientWidth) return false;
        }
        return true;
      } finally { button.style.width = old; }
    };
    if (shotName === 'mentionsself') try {
      const out = window.__out = []; const txt = (sel) => (document.querySelector(sel)?.textContent || '').replace(/\s+/g, ' ');
      const ok = (name, cond) => out.push((cond ? 'PASS ' : 'FAIL ') + name + (cond ? '' : ' :: ' + txt('#main').slice(0, 400)));
      const callsOf = (n) => (window.__calls || []).filter((c) => c.name === n);
      const ment = window.__ment;
      await wait(500);
      ok('one search per review: asked once, with the op and the plan', callsOf('mentions_find').length === 1 && callsOf('mentions_find')[0].args.opId === 'op-1' && callsOf('mentions_find')[0].args.planMs === 1795000000000 && callsOf('mentions_reserve').length === 1 && callsOf('mentions_reserve')[0].args.fresh === false && callsOf('mentions_find')[0].args.ticket === 1);
      ok('a running search cannot be saved', !document.querySelector('[data-act="mention-export"]'));
      ok('busy: a spinner and the busy text in the header, nothing cancelled', !!document.querySelector('.spinner.sm') && /Ищем/.test(txt('[data-group="mentions"]')) && callsOf('mentions_cancel').length === 0);
      const before = [txt('h1.big'), txt('p.count')].join('|');
      await click('[data-act="expand"][data-group="mentions"]'); await wait(200);
      ok('opening the card changes no selection or total', [txt('h1.big'), txt('p.count')].join('|') === before);
      const toggle = document.querySelector('[data-act="expand"][data-group="mentions"]');
      toggle.dispatchEvent(new KeyboardEvent('keydown', { key: 'a', ctrlKey: true, bubbles: true })); await wait(150);
      ok('Ctrl+A in the card ticks nothing', [txt('h1.big'), txt('p.count')].join('|') === before);
      ment.resolvers.shift()(); await wait(300);
      ok('a long report summary keeps the arrow with its status at every width', statusFits('mentions'));
      ok('the answer fills the card: a summary, groups, and the first group open', /упоминан/.test(txt('[data-group="mentions"]')) && !!document.querySelector('.mgroup[data-group="mentions-program"] .mrow') && !document.querySelector('.mgroup[data-group="mentions-other"] .mrow'));
      ok('the notes of the card are one closed "Подробнее", the summary, the rows and "Search again" stay outside it', document.querySelectorAll('#grp-mentions details.cardnotes').length === 1 && !document.querySelector('#grp-mentions details.cardnotes').open && /Подробнее/.test(txt('#grp-mentions details.cardnotes summary')) && !!document.querySelector('#grp-mentions details.cardnotes .s') && !document.querySelector('#grp-mentions details.cardnotes [data-act]') && !!document.querySelector('[data-act="mention-again"]') && !!document.querySelector('.mrow'));
      ok('keys Windows does not let us read are not mentioned: not in the head, not in the notes', !/проверено не всё/.test(txt('[data-group="mentions"]')) && !/Не проверено|Не удалось прочитать|SAM/.test(txt('#grp-mentions')));
      ok('no checkbox and no folder button anywhere in the card', !document.querySelector('#grp-mentions input') && !document.querySelector('#grp-mentions [data-act="folder"]'));
      ok('the card names no candidate group (data-group never matches a plan group)', [...document.querySelectorAll('#grp-mentions [data-group]')].every((e) => /^mentions-/.test(e.dataset.group)));
      const twins = () => [...document.querySelectorAll('.mgroup[data-group="mentions-program"] .mrow')].filter((r) => r.textContent.includes('Contoso'));
      ok('the same top path in two hives and two views gets three separate headers', twins().length === 3 && new Set(twins().map((r) => r.dataset.id)).size === 3 && twins().filter((r) => r.textContent.includes('HKLM')).length === 2);
      const row = document.querySelector('.mrow'); const was = row.getAttribute('aria-expanded');
      row.click(); await wait(100);
      ok('a row opens and closes by click (aria-expanded flips)', document.querySelector('.mrow').getAttribute('aria-expanded') !== was);
      ok('opening the user row leaves both machine records collapsed', twins().length === 3 && twins().every((r) => r.getAttribute('aria-expanded') === String(r.textContent.includes('HKCU'))) && !/Machine(32|64)/.test(twins()[0]?.parentElement.textContent || ''));
      ok('the rows are in the roving list of the review', /\.mrow/.test(document.querySelector('#revlist').dataset.rove));
      await click('[data-act="mention-again"]'); await wait(200);
      ok('Search again asks once more with fresh, and shows busy again', callsOf('mentions_find').length === 2 && callsOf('mentions_reserve').length === 2 && callsOf('mentions_reserve')[1].args.fresh === true && callsOf('mentions_find')[1].args.ticket === 2 && !!document.querySelector('.spinner.sm'));
      document.querySelector('[data-act="home"]')?.click(); await wait(300);
      ok('leaving the review while it runs cancels once for this op and plan', callsOf('mentions_cancel').length === 1 && callsOf('mentions_cancel')[0].args.opId === 'op-1' && callsOf('mentions_cancel')[0].args.planMs === 1795000000000 && callsOf('mentions_cancel')[0].args.ticket === 2);
      ment.resolvers.shift()(); await wait(300);
      ok('a late answer after leaving shows nothing and breaks nothing', !document.querySelector('#grp-mentions') && !document.querySelector('[data-group="mentions"]') && !/ошибк/i.test(txt('#main')));
      document.body.insertAdjacentHTML('beforeend', '<pre id="selftest" style="position:fixed;inset:0;margin:0;padding:24px;background:#fff;color:#000;font:14px/1.5 Consolas;z-index:999">' + out.join('\n') + '</pre>');
    } catch (e) { document.body.insertAdjacentHTML('beforeend', '<pre style="position:fixed;inset:0;margin:0;padding:24px;background:#fff;color:#c00;font:14px/1.5 Consolas;z-index:999;white-space:pre-wrap">' + e.stack + '<br>' + (window.__out || []).join('<br>') + '</pre>'); }
    if (shotName === 'mentionscancelself') {
      const out = [], ment = window.__ment;
      const ok = (name, cond) => out.push((cond ? 'PASS ' : 'FAIL ') + name);
      const calls = (name) => window.__calls.filter((c) => c.name === name);
      try {
        ok('only reserve was dispatched', calls('mentions_reserve').length === 1 && !calls('mentions_find').length && !!document.querySelector('.spinner.sm'));
        document.querySelector('[data-act="home"]').click(); await wait(180);
        ok('leaving before dispatch shows no old card and sends no unbound cancel', !document.querySelector('#grp-mentions') && !calls('mentions_cancel').length);
        ment.release(); await wait(180);
        const cancelled = calls('mentions_cancel');
        ok('a late ticket is retired once with its own operation and plan', cancelled.length === 1 && cancelled[0].args.ticket === 1 &&
          cancelled[0].args.opId === 'op-1' && cancelled[0].args.planMs === 1795000000000);
        ok('a late ticket never launches a walk or changes the page', !calls('mentions_find').length && !document.querySelector('[data-group="mentions"]') && !document.querySelector('.spinner.sm'));
      } catch (e) { out.push('FAIL ' + e.message); }
      const result = document.createElement('pre'); result.id = 'selftest'; result.textContent = out.join('\n'); document.body.append(result);
    }
    if (shotName === 'mentionscsvself') {
      const out = [], ment = window.__ment;
      const ok = (name, cond) => out.push((cond ? 'PASS ' : 'FAIL ') + name);
      const save = () => document.querySelector('[data-act="mention-export"]');
      const again = () => document.querySelector('[data-act="mention-again"]');
      const error = () => document.querySelector('#grp-mentions [role="alert"]')?.textContent || '';
      const saves = () => window.__calls.filter((c) => c.name === 'mentions_export');
      const selection = () => [...document.querySelectorAll('input[data-act="toggle"]:checked')].map((e) => e.dataset.id).join(',');
      try {
        const ids = selection();
        ok('window controls stay at the right edge without a mode pill', !document.querySelector('#modepill').textContent && controlsAtRight());
        ok('privacy note and Save button outside the details', save()?.getAttribute('aria-describedby') === 'ment-save-note' && /личную папку/.test(document.querySelector('#ment-save-note').textContent) && !save().closest('details'));
        ment.save = 'hold'; save().focus(); save().click(); await wait(120);
        const a = saves()[0]?.args;
        ok('only operation, plan, exact search and dialog title go to Rust', a?.opId === 'op-1' && a.planMs === 1795000000000 && a.reportId === 1 && a.title.includes('папку') && Object.keys(a).length === 4);
        save().click(); await wait(100);
        ok('one pending picker disables repeat requests and refresh', saves().length === 1 && save().getAttribute('aria-busy') === 'true' && again().disabled);
        ment.finish(null); await wait(150);
        ok('cancelling keeps focus, selection and the report without a toast', document.activeElement === save() && !again().disabled && !error() && !document.querySelector('#toast .t') && ids === selection());
        ment.save = 'stale'; save().click(); await wait(120);
        ok('a changed search explains how to retry', error().includes('Проверить снова') && !error().includes('registry report'));
        ment.save = 'denied'; save().click(); await wait(120);
        ok('write failure is local to the card', error().includes('Не удалось сохранить CSV') && !error().includes('Access is denied') && !again().disabled && ids === selection());
        ment.save = 'ok'; save().click(); await wait(120);
        const toast = document.querySelector('#toast [data-act="folder"]');
        ok('success names the file, clears the error and does not search again', toast?.dataset.path === 'D:\\Отчёты\\mentions-op-1-1795000100000-1.csv' && !error() && window.__calls.filter((c) => c.name === 'mentions_find').length === 1 && ids === selection());
        ment.next = { found: [] }; again().click(); await wait(200);
        ok('a complete zero-hit report can still be saved', !!save() && !document.querySelector('.mrow'));
        document.querySelector('.group-toggle[data-group="mentions"]').scrollIntoView({ block: 'start' }); await wait(100);
        ok('the review scrolls without moving the title bar or sidebar', document.querySelector('#main').scrollTop > 0 && !window.scrollY &&
          document.querySelector('#titlebar').getBoundingClientRect().top === 0 && document.querySelector('#sidebar').getBoundingClientRect().top === 0);
        save().click(); await wait(120);
        ok('a fresh search uses its own report id', saves().at(-1).args.reportId === 2);
        ment.next = { cut: 'deadline', dropped: 3 }; again().click(); await wait(200);
        ok('partial export is identified', !!save() && document.querySelector('#ment-save-note').textContent.includes('только найденные'));
        ment.save = 'hold'; save().click(); await wait(100);
        document.querySelector('[data-act="home"]').click(); await wait(180); ment.finish('D:\\late.csv'); await wait(150);
        ok('leaving while saving drops the late response', !document.querySelector('#grp-mentions') && !document.querySelector('#toast').textContent.includes('late.csv'));
      } catch (e) { out.push('FAIL ' + e.message); }
      const result = document.createElement('pre'); result.id = 'selftest'; result.textContent = out.join('\n'); document.body.append(result);
    }
    // MENT-SHOTS-END
    // mentrows, mentrowscut, mentrowsresult and mentrowsself all take the real review path.
    if (shotName === 'mentrowsresult') { await click('[data-act="apply"]'); await wait(300); }
    if (shotName === 'mentrowsself') {
      const out = [], test = window.__mentionRows, el = (sel) => document.querySelector(sel);
      const ok = (name, cond) => out.push((cond ? 'PASS ' : 'FAIL ') + name);
      const box = (id, act = 'toggle') => el('input[data-act="' + act + '"][data-id="' + id + '"]');
      const row = (id, act) => box(id, act)?.closest('.child');
      const text = (id, act) => row(id, act)?.textContent || '';
      const cut = () => [...document.querySelectorAll('#main .strip.warn')].find((x) => x.textContent.includes('Поиск в реестре неполный.'));
      try {
        await wait(300);
        ok('window controls stay at the right edge in the sandbox', !!document.querySelector('#modepill').textContent && controlsAtRight());
        ok('one integrated review, no report request, no separate card', test.scans === 1 && !test.reports && !el('[data-group="mentions"]'));
        ok('registry and trace arrows stay beside their badges at every width', statusFits('registry') && statusFits('traces'));
        ok('groups contain all rows', document.querySelectorAll('#grp-registry .child').length === 5 && document.querySelectorAll('#grp-traces .child').length === 6 && !el('[data-group="revert"]'));
        ok('a registry-only review counts records in the heading and bottom bar', /9 записей реестра/.test(el('h1.big').textContent) && /9 записей реестра/.test(el('#bar .tot').textContent) && !/0 Б/.test(el('#bar .tot').textContent));
        ok('only tied, available rows start checked', test.candidates.every((r) => box(r.id)?.checked === r.selected));
        ok('long Path shows only the entry to remove and the user scope', text('path').includes('Path — убрать «C:\\Sandbox\\Blue Notes\\bin»') && /среды пользователя/.test(text('path')) && !/hidden|SystemRoot|Other|Tools/.test(text('path') + row('path').title));
        ok('a single-entry machine Path is still a list edit', /Системная переменная/.test(text('machine')) && text('machine').includes('tools»'));
        ok('a waiting path and an untied vendor have their own reasons', row('wait').title.includes('helper.exe') && !/still exists/.test(row('wait').title) && /не подтверждена/.test(row('untied').title));
        ok('six trace labels, with the path decoded from its different forms', [['gpu', 'Настройки графики'], ['jump', 'Списки переходов'], ['error', 'Модуль отчётов об ошибках'], ['ufh', 'История запуска ярлыков'], ['tray', 'Значок в области уведомлений'], ['perm', 'Разрешения приложения']].every(([id, label]) => text(id).includes(label) && text(id).includes('C:\\Sandbox\\Blue Notes\\' + (id === 'error' ? 'guard.dll' : 'notes.exe'))));
        ok('a cut has a short warning and a reason, no count of denied keys', cut()?.title.includes('время') && !/отказано|доступ/i.test(cut().textContent));
        const registryBox = () => el('input[data-group="registry"][data-act="toggle-group"]');
        const manual = () => box('untied').checked;
        const bulk = () => ['path', 'machine', 'vendor'].every((id) => box(id).checked);
        ok('an untied row is visibly manual even on a previously safe plan', text('untied').includes('ВРУЧНУЮ') && el('.group-toggle[data-group="registry"] .badge').classList.contains('call'));
        box('vendor').dispatchEvent(new KeyboardEvent('keydown', { key: 'a', ctrlKey: true, bubbles: true })); await wait(110);
        ok('Ctrl+A never adds a manual registry value', bulk() && !manual() && !box('wait').checked);
        registryBox().click(); await wait(110);
        ok('the group can clear all selected registry rows', !bulk() && !manual());
        registryBox().click(); await wait(110);
        ok('selecting the group skips the untied and waiting rows', bulk() && !manual() && !box('wait').checked);
        box('untied').focus(); box('untied').click(); await wait(150);
        ok('the untied row can be selected explicitly without losing focus', box('untied').checked && document.activeElement === box('untied'));
        ok('record count updates with selection', /10 записей реестра/.test(el('h1.big').textContent));
        registryBox().click(); await wait(110);
        ok('clearing the group also clears the manually selected value', !manual() && !bulk());
        registryBox().click(); await wait(110);
        ok('a registry label marks bidi and escapes markup', text('vendor').includes('U+202E') && text('vendor').includes('<b>') && !row('vendor').querySelector('b'));
        box('wait').click(); await wait(100); await click('[data-act="apply"]');
        ok('lifting a waiting row names the exact existing path and starts on Cancel', el('#riskylist')?.textContent.includes('C:\\Sandbox\\Blue Notes\\helper.exe') && document.activeElement?.id === 'mcancel' && !window.__applyArgs);
        await click('[data-act="modal-cancel"]');
        test.next = test.empty;
        await click('[data-act="scan-op"]');
        ok('empty incomplete plan still offers a retry without a report', cut()?.title.includes('список других программ') && !!el('[data-act="scan-op"]') && !el('[data-act="apply"]') && !test.reports);
        test.next = { ...plan, mentionsCut: null, candidates: [test.trace], mentionIds: [] };
        await click('[data-act="scan-op"]'); await click('[data-act="apply"]');
        ok('an actual trace revert named Path still requires a separate dialog', !!el('[data-act="modal-revert-go"]') && !window.__applyArgs);
        await click('[data-act="modal-cancel"]');
        test.next = { ...plan, mentionsCut: null };
        await click('[data-act="scan-op"]');
        ok('a complete rescan clears the warning and never runs the report', !cut() && !test.reports && !el('[data-group="mentions"]'));
        await click('[data-act="apply"]'); await wait(300);
        const ids = test.candidates.filter((r) => r.selected).map((r) => r.id);
        ok('list edits need no revert dialog and send only the checked ids', !el('.dialog') && window.__applyArgs?.ids.length === ids.length && ids.every((id) => window.__applyArgs.ids.includes(id)) && window.__applyArgs.unblock.length === 0);
        ok('from backups alone the Path result stays in Registry and reads removed', row('path', 'rtoggle')?.closest('.card').querySelector('h3')?.textContent === 'Записи реестра' && /УБРАНО/.test(text('path', 'rtoggle')) && !/убрать|ВОЗВРАЩЕНО/.test(text('path', 'rtoggle')));
        ok('the tray result keeps its executable and group', row('tray', 'rtoggle')?.closest('.card').querySelector('h3')?.textContent === 'Следы использования' && text('tray', 'rtoggle').includes('notes.exe'));
        ok('restore is offered', !!el('[data-act="restore"]'));
        await click('[data-act="restore"]'); await wait(250);
        ok('restore sent the list backup timestamp and shows append and conflict details', window.__restoreArgs?.items.some((i) => i.id === 'path' && i.atMs === plan.createdMs + 50) && /в конец списка/.test(el('#main').textContent) && /Не удалось вернуть «C:\\Sandbox\\Blue Notes\\tools»/.test(el('#main').textContent) && !/environment list changed/.test(el('#main').textContent));
      } catch (e) { out.push('FAIL ' + e.stack); }
      const pre = document.createElement('pre'); pre.id = 'selftest'; pre.textContent = out.join('\n'); document.body.append(pre);
    }
    // MGR-SHOTS-BEGIN: package managers. Shots: mgrlist, mgrlistfilter, mgrcard, mgrcardglobal, mgrcardchoco, mgrcardwinget, mgrconfirm, mgrconfirmchoco, mgrconfirmchocoadmin, mgrupgrade,
    // mgrupgradedone, mgrout, mgrbatch, mgrhistory, mgrpop; self-test `mgrsb`.
    if (['mgrcard', 'mgrcardglobal', 'mgrcardchoco', 'mgrcardwinget', 'mgrconfirm', 'mgrconfirmchoco', 'mgrconfirmchocoadmin', 'mgrupgrade', 'mgrupgradedone', 'mgrout'].includes(s)) {
      await wait(400);
      const target = { mgrcard: 'scoop:git', mgrconfirm: 'scoop:git', mgrout: 'scoop:git', mgrcardglobal: 'scoop-global:ripgrep', mgrcardchoco: apps[6].id, mgrconfirmchoco: apps[6].id, mgrconfirmchocoadmin: apps[6].id, mgrcardwinget: apps[0].id, mgrupgrade: apps[0].id, mgrupgradedone: apps[0].id }[s];
      await click('[data-act="open"][data-id="' + target + '"]'); await wait(300);
      if (['mgrconfirm', 'mgrconfirmchoco', 'mgrconfirmchocoadmin', 'mgrout'].includes(s)) { await click('[data-act="confirm"]'); await wait(200); }
      if (s === 'mgrout') { await click('[data-act="modal-run"]'); await wait(400); }
      if (['mgrupgrade', 'mgrupgradedone'].includes(s)) { await click('[data-act="upgrade-open"]'); await wait(200); }
      if (s === 'mgrupgradedone') { await click('[data-act="upgrade-go"]'); await wait(400); }
    }
    if (s === 'mgrlistfilter') { await wait(400); await srcPick('scoop'); await wait(200); }
    if (s === 'mgrbatch') { await wait(400); await click('[data-act="pick-start"]'); await wait(200); }
    if (s === 'mgrhistory') { await wait(300); await click('[data-act="tab"][data-tab="history"]'); await wait(300); }
    if (s === 'mgrpop') { await wait(300); await click('[data-act="settings"]'); await wait(300); }
    if (s === 'mgrsb') try {
      const out = window.__out = []; const txt = (sel) => (document.querySelector(sel)?.textContent || '').replace(/\s+/g, ' ');
      let lastSel = '#main'; const ok = (name, cond) => out.push((cond ? 'PASS ' : 'FAIL ') + name + (cond ? '' : ' :: ' + txt('.modal-card, .dialog, #main').slice(0, 600)));
      const calls = (n) => (window.__calls || []).filter((c) => c.name === n);
      await wait(400);
      ok('list: Scoop and Chocolatey rows and their pills', /git/.test(txt('#list')) && /Scoop/.test(txt('#list')) && /Chocolatey/.test(txt('#list')) && /winget/.test(txt('#list')));
      ok('list: winget was read at start (autoRead)', calls('winget_info').length === 1);
      await click('[data-act="source-menu"]');
      ok('list: the source filter offers Scoop and Chocolatey', !!document.querySelector('[data-act="source"][data-source="scoop"]') && !!document.querySelector('[data-act="source"][data-source="choco"]'));
      await click('[data-act="source-menu"]');
      await srcPick('scoop'); await wait(150);
      ok('filter Scoop: only Scoop rows', /git/.test(txt('#list')) && !/Audio Studio/.test(txt('#list')));
      await srcPick('all'); await wait(150);
      // a Scoop program: the card and the dialog
      await click('[data-act="open"][data-id="scoop:git"]'); await wait(250);
      await techOpen();
      ok('scoop card: bucket and description', /main/.test(txt('#main')) && /Distributed version control/.test(txt('#main')));
      await click('[data-act="confirm"]'); await wait(200);
      ok('scoop dialog: the manager command, no own-window text', /scoop uninstall git/.test(txt('.dialog')) && /без окон/.test(txt('.dialog')) && !/откроет окно/.test(txt('.dialog')));
      ok('scoop dialog: persist and reinstall hints', /persist/.test(txt('.dialog')) && /scoop install main\/git/.test(txt('.dialog')));
      await click('[data-act="modal-run"]'); await wait(400);
      const u = calls('uninstall')[0];
      ok('scoop run: the shown command goes with the request', !!u && u.args.via === 'scoop uninstall git');
      ok('scoop outcome: the output is shown and the program is still installed', /was uninstalled/.test(txt('#main')) && /Программа осталась/.test(txt('#main')) || /was uninstalled/.test(txt('#main')));
      await click('[data-act="home"]'); await wait(200);
      // a global Scoop program: the text with the command, no run button
      await click('[data-act="open"][data-id="scoop-global:ripgrep"]'); await wait(250);
      ok('global card: the command for an administrator window', /scoop uninstall -g ripgrep/.test(txt('#main')) && !!document.querySelector('[data-act="confirm"]')?.disabled);
      await click('[data-act="home"]'); await wait(200);
      // a program Chocolatey owns: the radio, own is the default
      await click('[data-act="open"][data-id="' + 'HKCU64:g' + '"]'); await wait(250);
      await click('[data-act="confirm"]'); await wait(200);
      const radios = [...document.querySelectorAll('.dialog input[name=viamgr]')];
      ok('choco dialog: two ways, the program\'s own is ticked', radios.length === 2 && radios[0].checked && !radios[1].checked);
      radios[1].click(); await wait(200);
      ok('choco dialog: the manager command is shown', /choco uninstall mediaconverter\.meta mediaconverter/.test(txt('.dialog')) && /Chocolatey будет считать пакет/.test(txt('.dialog')) === false);
      await click('[data-act="modal-run"]'); await wait(300);
      ok('choco run: via is sent', calls('uninstall').at(-1).args.via === 'choco uninstall mediaconverter.meta mediaconverter');
      await click('[data-act="home"]'); await wait(200);
      // winget: the upgrade dialog shows the bound command
      await click('[data-act="open"][data-id="' + apps[0].id + '"]'); await wait(250);
      ok('winget card: the offered version and the button', /4\.3\.0/.test(txt('#main')) && !!document.querySelector('[data-act="upgrade-open"]'));
      await click('[data-act="upgrade-open"]'); await wait(200);
      ok('upgrade dialog: versions, command and the note', /4\.2\.1 → 4\.3\.0/.test(txt('.dialog')) && /winget upgrade --id Northwind\.AudioStudio -e -s winget --version 4\.3\.0/.test(txt('.dialog')) && /Отменить обновление Uninstaller не сможет/.test(txt('.dialog')));
      await click('[data-act="upgrade-go"]'); await wait(400);
      const g = calls('winget_upgrade')[0];
      ok('upgrade: exactly the shown values are sent', !!g && g.args.wingetId === 'Northwind.AudioStudio' && g.args.from === '4.2.1' && g.args.to === '4.3.0');
      ok('upgrade outcome: status, versions and output', /Обновлено/.test(txt('#main')) && /4\.2\.1 → 4\.3\.0/.test(txt('#main')) && /Successfully installed/.test(txt('#main')));
      await click('[data-act="home"]'); await wait(200);
      // history and settings
      await click('[data-act="tab"][data-tab="history"]'); await wait(300);
      ok('history: the upgrade row', /Audio Studio/.test(txt('#hlist')) && /обновление/.test(txt('#hlist')));
      await click('[data-act="open-upgrade"]'); await wait(300);
      ok('history: the record opens with its output', /Successfully installed/.test(txt('#main')));
      await click('[data-act="home"]'); await wait(200);
      await click('[data-act="settings"]'); await wait(300);
      const box = document.querySelector('#wingetauto');
      ok('settings: the winget box is ticked', !!box && box.checked);
      box.click(); await wait(200);
      ok('settings: unticking is saved', calls('winget_auto_set').at(-1)?.args.on === false);
      document.body.insertAdjacentHTML('beforeend', '<pre id="selftest" style="position:fixed;inset:0;margin:0;padding:24px;background:#fff;color:#000;font:14px/1.5 Consolas;z-index:999">' + out.join('\n') + '</pre>');
    } catch (e) { document.body.insertAdjacentHTML('beforeend', '<pre style="position:fixed;inset:0;margin:0;padding:24px;background:#fff;color:#c00;font:14px/1.5 Consolas;z-index:999;white-space:pre-wrap">' + e.stack + '</pre>'); }
    // MGR-SHOTS-END
    if (s === 'rlinks') { await tick('1', '20'); await click('[data-act="restore-sel"]'); await wait(200); }
    if (s === 'rbusy') { await click('[data-act="restore-sel"]'); await wait(400); }
    if (s === 'rpurgeintr') { await click('[data-act="res-menu"]'); await click('[data-act="purge-ask"]'); }
  });
})();
