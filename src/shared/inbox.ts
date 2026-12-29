import type { InboxProposal } from './ipc'
import { linkTargetFromSelection } from './links'

/** Texto que puede ser parte de un nombre de archivo y de un `[[enlace]]`: sin barras ni puntos al inicio. */
export function fileTitle(raw: unknown, max = 80): string {
  const text = typeof raw === 'string' ? raw.replace(/\s+/g, ' ').trim().slice(0, max) : ''
  return linkTargetFromSelection(text, max).replace(/^[. ]+/, '')
}

/** Título de la nota de `project`: el sugerido o, si no hay, su primer tema. Es el que se muestra y el que se guarda. */
export function inboxNoteTitle(proposal: InboxProposal, project: string): string {
  const own = Object.hasOwn(proposal.titles, project) ? proposal.titles[project] : ''
  return fileTitle(own) || fileTitle(proposal.topics.find((x) => x.project === project)?.text)
}
