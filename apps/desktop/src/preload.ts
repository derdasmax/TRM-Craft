import { contextBridge, ipcRenderer, webUtils } from 'electron'

// Die Oberfläche hängt mehr als 10 Ereignis-Zuhörer an (jeder `on` ein eigener): Das ist gewollt, die Warnung wäre nur Lärm im Protokoll.
ipcRenderer.setMaxListeners(100)

const INVOKE = 'trm:invoke'
const EVENT = 'trm:event'

// Bewusst keine Typen-Importe zur Laufzeit: Preload bleibt minimal und sandbox-tauglich.
contextBridge.exposeInMainWorld('trm', {
  invoke: (command: string, args?: unknown) => ipcRenderer.invoke(INVOKE, command, args),
  // Electron entfernt `File.path`; der echte Pfad kommt nur über webUtils.
  pathForFile: (file: File) => webUtils.getPathForFile(file),
  on: (event: string, cb: (payload: unknown) => void) => {
    const handler = (_e: unknown, name: string, payload: unknown) => {
      if (name === event) cb(payload)
    }
    ipcRenderer.on(EVENT, handler)
    return () => ipcRenderer.removeListener(EVENT, handler)
  },
})
