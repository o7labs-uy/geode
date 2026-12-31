import { ipcRenderer } from './tauriIpc'
import { getCurrentWindow } from '@tauri-apps/api/window'
import { IPC, type AgentStep, type ExternalChange, type GeodeApi, type InboxState, type MeaningState,
  UpdateState } from '@shared/ipc'

/**
 * Puente único hacia Rust. Expone SOLO la superficie tipada `GeodeApi`;
 * nada de `invoke` crudo. Si algo no está acá, la interfaz no
 * puede hacerlo (ver docs/ARCHITECTURE.md).
 */
const api: GeodeApi = {
  ping: () => ipcRenderer.invoke(IPC.ping),
  getAppInfo: () => ipcRenderer.invoke(IPC.appInfo),
  window: {
    minimize: () => ipcRenderer.send(IPC.windowMinimize),
    toggleMaximize: () => ipcRenderer.send(IPC.windowMaximizeToggle),
    close: () => ipcRenderer.send(IPC.windowClose),
    isMaximized: () => ipcRenderer.invoke(IPC.windowIsMaximized),
    onMaximizeChange: (cb) => {
      const handler = (_e: null, maximized: boolean): void => cb(maximized)
      ipcRenderer.on(IPC.windowMaximizeChanged, handler)
      return () => ipcRenderer.removeListener(IPC.windowMaximizeChanged, handler)
    }
  },
  vault: {
    open: () => ipcRenderer.invoke(IPC.vaultOpen),
    current: () => ipcRenderer.invoke(IPC.vaultCurrent),
    list: () => ipcRenderer.invoke(IPC.vaultList),
    switch: (root) => ipcRenderer.invoke(IPC.vaultSwitch, root),
    cloneFromGithub: (cloneUrl) => ipcRenderer.invoke(IPC.vaultCloneFromGithub, cloneUrl),
    createWithRepo: (name, isPrivate, location) =>
      ipcRenderer.invoke(IPC.vaultCreateWithRepo, name, isPrivate, location),
    createLocal: (name, location, open) => ipcRenderer.invoke(IPC.vaultCreateLocal, name, location, open),
    defaultLocation: () => ipcRenderer.invoke(IPC.vaultDefaultLocation),
    pickLocation: () => ipcRenderer.invoke(IPC.vaultPickLocation),
    tree: () => ipcRenderer.invoke(IPC.vaultTree),
    readNote: (path) => ipcRenderer.invoke(IPC.vaultReadNote, path),
    writeNote: (path, content) => ipcRenderer.invoke(IPC.vaultWriteNote, path, content),
    createNote: (dir) => ipcRenderer.invoke(IPC.vaultCreateNote, dir),
    createFolder: (dir) => ipcRenderer.invoke(IPC.vaultCreateFolder, dir),
    rename: (from, to) => ipcRenderer.invoke(IPC.vaultRename, from, to),
    delete: (path) => ipcRenderer.invoke(IPC.vaultDelete, path),
    revealInExplorer: (path) => ipcRenderer.invoke(IPC.vaultReveal, path),
    duplicate: (path) => ipcRenderer.invoke(IPC.vaultDuplicate, path),
    moveToVault: (path, root) => ipcRenderer.invoke(IPC.vaultMoveTo, path, root),
    remove: (root, opts) => ipcRenderer.invoke(IPC.vaultRemove, root, opts),
    createNoteAt: (path, content) => ipcRenderer.invoke(IPC.vaultCreateNoteAt, path, content),
    search: (query) => ipcRenderer.invoke(IPC.vaultSearch, query),
    backlinks: (path) => ipcRenderer.invoke(IPC.vaultBacklinks, path),
    updateLinks: (from, to) => ipcRenderer.invoke(IPC.vaultUpdateLinks, from, to),
    saveAttachment: (name, data, notePath) => ipcRenderer.invoke(IPC.vaultSaveAttachment, name, data, notePath ?? null),
    tags: () => ipcRenderer.invoke(IPC.vaultTags),
    getViews: () => ipcRenderer.invoke(IPC.vaultViewsGet),
    setViews: (views) => ipcRenderer.invoke(IPC.vaultViewsSet, views),
    table: (folder, query) => ipcRenderer.invoke(IPC.vaultTable, folder, query),
    graph: () => ipcRenderer.invoke(IPC.vaultGraph),
    getDraft: (path) => ipcRenderer.invoke(IPC.vaultDraftGet, path),
    setDraft: (path, draft) => ipcRenderer.invoke(IPC.vaultDraftSet, path, draft),
    discardDraft: (path) => ipcRenderer.invoke(IPC.vaultDraftDiscard, path),
    tasks: () => ipcRenderer.invoke(IPC.vaultTasks),
    obsidianConfig: () => ipcRenderer.invoke(IPC.vaultObsidianConfig),
    getBookmarks: () => ipcRenderer.invoke(IPC.vaultBookmarksGet),
    setBookmarks: (paths) => ipcRenderer.invoke(IPC.vaultBookmarksSet, paths),
    openExternal: (path) => ipcRenderer.invoke(IPC.vaultOpenExternal, path),
    exportPdf: (name) => ipcRenderer.invoke(IPC.vaultExportPdf, name),
    onExternalChange: (cb) => {
      const handler = (_e: null, info: ExternalChange): void => cb(info)
      ipcRenderer.on(IPC.vaultExternalChange, handler)
      return () => ipcRenderer.removeListener(IPC.vaultExternalChange, handler)
    }
  },
  inbox: {
    state: () => ipcRenderer.invoke(IPC.inboxState),
    setConfig: (config) => ipcRenderer.invoke(IPC.inboxSetConfig, config),
    propose: (file) => ipcRenderer.invoke(IPC.inboxPropose, file),
    suggest: (file) => ipcRenderer.invoke(IPC.inboxSuggest, file),
    apply: (file, version, action) => ipcRenderer.invoke(IPC.inboxApply, file, version, action),
    openFolder: () => ipcRenderer.invoke(IPC.inboxOpenFolder),
    onChange: (cb) => {
      const handler = (_e: null, state: InboxState): void => cb(state)
      ipcRenderer.on(IPC.inboxChanged, handler)
      return () => ipcRenderer.removeListener(IPC.inboxChanged, handler)
    }
  },
  mcp: {
    info: () => ipcRenderer.invoke(IPC.mcpInfo)
  },
  git: {
    commit: (message) => ipcRenderer.invoke(IPC.gitCommit, message),
    graph: () => ipcRenderer.invoke(IPC.gitGraph),
    checkout: (oid) => ipcRenderer.invoke(IPC.gitCheckout, oid),
    changes: () => ipcRenderer.invoke(IPC.gitChanges),
    push: () => ipcRenderer.invoke(IPC.gitPush),
    pendingPush: () => ipcRenderer.invoke(IPC.gitPendingPush),
    onPulled: (cb) => {
      const handler = (_e: null, info?: { cloudCopies?: string[] }): void =>
        cb({ cloudCopies: info?.cloudCopies ?? [] })
      ipcRenderer.on(IPC.gitPulled, handler)
      return () => ipcRenderer.removeListener(IPC.gitPulled, handler)
    },
    createBranch: (fromOid, name) => ipcRenderer.invoke(IPC.gitCreateBranch, fromOid, name),
    mergeBranch: () => ipcRenderer.invoke(IPC.gitMergeBranch),
    commitDiff: (oid) => ipcRenderer.invoke(IPC.gitCommitDiff, oid),
    addTag: (oid, name) => ipcRenderer.invoke(IPC.gitAddTag, oid, name),
    removeTag: (name) => ipcRenderer.invoke(IPC.gitRemoveTag, name),
    deleteBranch: (name) => ipcRenderer.invoke(IPC.gitDeleteBranch, name),
    noteHistory: (path) => ipcRenderer.invoke(IPC.gitNoteHistory, path),
    cloudOrigin: (note, copy) => ipcRenderer.invoke(IPC.gitCloudOrigin, note, copy),
    noteVersions: (path) => ipcRenderer.invoke(IPC.gitNoteVersions, path),
    readNoteAt: (oid, path) => ipcRenderer.invoke(IPC.gitReadNoteAt, oid, path),
    treeAt: (oid) => ipcRenderer.invoke(IPC.gitTreeAt, oid),
    restoreTree: (oid) => ipcRenderer.invoke(IPC.gitRestoreTree, oid),
    changedFiles: (oid) => ipcRenderer.invoke(IPC.gitChangedFiles, oid),
    pendingLineStat: () => ipcRenderer.invoke(IPC.gitPendingLineStat),
    pendingFiles: () => ipcRenderer.invoke(IPC.gitPendingFiles)
  },
  github: {
    getConfig: () => ipcRenderer.invoke(IPC.githubGetConfig),
    startDeviceFlow: () => ipcRenderer.invoke(IPC.githubStartDeviceFlow),
    completeDeviceFlow: () => ipcRenderer.invoke(IPC.githubCompleteDeviceFlow),
    setRemote: (url) => ipcRenderer.invoke(IPC.githubSetRemote, url),
    setAutoPush: (autoPush) => ipcRenderer.invoke(IPC.githubSetAutoPush, autoPush),
    disconnect: () => ipcRenderer.invoke(IPC.githubDisconnect),
    listRepos: () => ipcRenderer.invoke(IPC.githubListRepos)
  },
  backup: {
    enable: () => ipcRenderer.invoke(IPC.vaultEnableBackup),
    enableFor: (root) => ipcRenderer.invoke(IPC.vaultBackupOther, root),
    getOnboarding: () => ipcRenderer.invoke(IPC.backupOnboardingGet),
    setOnboarding: (state) => ipcRenderer.invoke(IPC.backupOnboardingSet, state),
    openSignup: () => ipcRenderer.invoke(IPC.backupOpenSignup)
  },
  i18n: {
    get: () => ipcRenderer.invoke(IPC.i18nGet),
    set: (pref) => ipcRenderer.invoke(IPC.i18nSet, pref)
  },
  tour: {
    get: () => ipcRenderer.invoke(IPC.tourGet),
    set: (state) => ipcRenderer.invoke(IPC.tourSet, state)
  },
  ai: {
    getConfig: () => ipcRenderer.invoke(IPC.aiGetConfig),
    setKey: (key) => ipcRenderer.invoke(IPC.aiSetKey, key),
    clearKey: () => ipcRenderer.invoke(IPC.aiClearKey),
    setModel: (model) => ipcRenderer.invoke(IPC.aiSetModel, model),
    setEnabled: (enabled) => ipcRenderer.invoke(IPC.aiSetEnabled, enabled),
    listModels: () => ipcRenderer.invoke(IPC.aiListModels),
    suggestMessage: () => ipcRenderer.invoke(IPC.aiSuggestMessage),
    suggestVersion: () => ipcRenderer.invoke(IPC.aiSuggestVersion),
    generateText: (instruction, selection, before) =>
      ipcRenderer.invoke(IPC.aiGenerateText, instruction, selection, before),
    usage: () => ipcRenderer.invoke(IPC.aiUsage),
    setDictationModel: (model) => ipcRenderer.invoke(IPC.aiSetDictationModel, model),
    transcribe: (wav) => ipcRenderer.invoke(IPC.aiTranscribe, wav),
    setEngine: (engine) => ipcRenderer.invoke(IPC.aiSetEngine, engine),
    setCliModel: (engine, model) => ipcRenderer.invoke(IPC.aiSetCliModel, engine, model),
    detectClis: () => ipcRenderer.invoke(IPC.aiDetectClis),
    testEngine: (engine) => ipcRenderer.invoke(IPC.aiTestEngine, engine),
    askAgent: (turns, activeNote, sessionId) => ipcRenderer.invoke(IPC.aiAgentAsk, turns, activeNote, sessionId),
    listSessions: () => ipcRenderer.invoke(IPC.aiSessionsList),
    readSession: (id) => ipcRenderer.invoke(IPC.aiSessionRead, id),
    deleteSession: (id) => ipcRenderer.invoke(IPC.aiSessionDelete, id),
    restoreSession: (id) => ipcRenderer.invoke(IPC.aiSessionRestore, id),
    getSessionsCloud: () => ipcRenderer.invoke(IPC.aiSessionsCloudGet),
    setSessionsCloud: (on) => ipcRenderer.invoke(IPC.aiSessionsCloudSet, on),
    cancelAgent: () => ipcRenderer.invoke(IPC.aiAgentCancel),
    onAgentStep: (cb) => {
      const handler = (_e: null, step: AgentStep): void => cb(step)
      ipcRenderer.on(IPC.aiAgentStep, handler)
      return () => ipcRenderer.removeListener(IPC.aiAgentStep, handler)
    }
  },
  snapshots: {
    get: () => ipcRenderer.invoke(IPC.snapshotsGet),
    set: (cadenceMinutes) => ipcRenderer.invoke(IPC.snapshotsSet, cadenceMinutes),
    setAiTitles: (enabled) => ipcRenderer.invoke(IPC.snapshotsSetAiTitles, enabled)
  },
  advanced: {
    get: () => ipcRenderer.invoke(IPC.advancedGet),
    set: (enabled) => ipcRenderer.invoke(IPC.advancedSet, enabled)
  },
  asr: {
    status: () => ipcRenderer.invoke(IPC.asrStatus),
    setEngine: (engine) => ipcRenderer.invoke(IPC.asrSetEngine, engine),
    download: () => ipcRenderer.invoke(IPC.asrDownload),
    cancel: () => ipcRenderer.invoke(IPC.asrCancel),
    remove: () => ipcRenderer.invoke(IPC.asrRemove),
    onChange: (cb) => {
      const handler = (_e: null, status: Parameters<typeof cb>[0]): void => cb(status)
      ipcRenderer.on(IPC.asrChanged, handler)
      return () => ipcRenderer.removeListener(IPC.asrChanged, handler)
    }
  },
  dictation: {
    onCommand: (cb) => {
      const handler = (_e: null, cmd: Parameters<typeof cb>[0]): void => cb(cmd)
      ipcRenderer.on(IPC.dictationCommand, handler)
      return () => ipcRenderer.removeListener(IPC.dictationCommand, handler)
    },
    reportStatus: (status) => ipcRenderer.send(IPC.dictationStatus, status),
    getShortcut: () => ipcRenderer.invoke(IPC.dictationGetShortcut)
  },
  shortcuts: {
    get: () => ipcRenderer.invoke(IPC.shortcutsGet),
    set: (id, accelerator) => ipcRenderer.invoke(IPC.shortcutsSet, id, accelerator),
    onChange: (cb) => {
      const handler = (_e: null, state: Parameters<typeof cb>[0]): void => cb(state)
      ipcRenderer.on(IPC.shortcutsChanged, handler)
      return () => ipcRenderer.removeListener(IPC.shortcutsChanged, handler)
    }
  },
  spell: {
    languages: () => ipcRenderer.invoke(IPC.spellLanguages),
    check: (words) => ipcRenderer.invoke(IPC.spellCheck, words),
    suggest: (word) => ipcRenderer.invoke(IPC.spellSuggest, word),
    add: (word) => ipcRenderer.invoke(IPC.spellAdd, word)
  },
  meaning: {
    get: () => ipcRenderer.invoke(IPC.meaningGet),
    set: (change) => ipcRenderer.invoke(IPC.meaningSet, change),
    search: (query) => ipcRenderer.invoke(IPC.meaningSearch, query),
    onChange: (cb) => {
      const handler = (_e: null, state: MeaningState): void => cb(state)
      ipcRenderer.on(IPC.meaningChanged, handler)
      return () => ipcRenderer.removeListener(IPC.meaningChanged, handler)
    }
  },
  updates: {
    get: () => ipcRenderer.invoke(IPC.updateGet),
    check: () => ipcRenderer.invoke(IPC.updateCheck),
    install: () => ipcRenderer.invoke(IPC.updateInstall),
    onChange: (cb) => {
      const handler = (_e: null, state: UpdateState): void => cb(state)
      ipcRenderer.on(IPC.updateChanged, handler)
      return () => ipcRenderer.removeListener(IPC.updateChanged, handler)
    }
  },
  plugins: {
    catalog: () => ipcRenderer.invoke(IPC.pluginsCatalog),
    install: (id) => ipcRenderer.invoke(IPC.pluginsInstall, id),
    uninstall: (id) => ipcRenderer.invoke(IPC.pluginsUninstall, id),
    list: () => ipcRenderer.invoke(IPC.pluginsList),
    getEnabled: () => ipcRenderer.invoke(IPC.pluginsGetEnabled),
    openDir: () => ipcRenderer.invoke(IPC.pluginsOpenDir),
    setEnabled: (id, enabled) => ipcRenderer.invoke(IPC.pluginsSetEnabled, id, enabled),
    readSource: (id) => ipcRenderer.invoke(IPC.pluginsReadSource, id)
  }
}

window.geode = api

// ── Barra de título: WebView2 no mueve la ventana con `-webkit-app-region` ──
function isDragRegion(target: EventTarget | null): boolean {
  // La propiedad se hereda: vale la del ancestro más cercano que la declare (ver index.css).
  return (
    target instanceof Element &&
    !target.closest('button, input, select, textarea, a') &&
    getComputedStyle(target).getPropertyValue('--app-region').trim() === 'drag'
  )
}
document.addEventListener('mousedown', (e) => {
  if (e.button !== 0 || !isDragRegion(e.target)) return
  if (e.detail === 2) api.window.toggleMaximize()
  else void getCurrentWindow().startDragging()
})
