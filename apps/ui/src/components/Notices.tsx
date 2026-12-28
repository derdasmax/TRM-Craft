import { CrashDialog } from './CrashDialog'
import { ErrorBoundary } from './ErrorBoundary'
import { ProblemCard } from './ProblemParts'
import { UpdateDialog } from './UpdateDialog'
import { UpdatedNote } from './UpdatedNote'

/** Alles, was sich von selbst meldet. Jeder Teil für sich abgesichert: Ein Fehler hier darf nie die App mitnehmen. */
export function Notices() {
  return (
    <>
      <ErrorBoundary variant="inline"><ProblemCard /></ErrorBoundary>
      <ErrorBoundary variant="inline"><UpdateDialog /></ErrorBoundary>
      <ErrorBoundary variant="inline"><UpdatedNote /></ErrorBoundary>
      <ErrorBoundary variant="inline"><CrashDialog /></ErrorBoundary>
    </>
  )
}
