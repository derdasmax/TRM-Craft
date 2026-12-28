import { PageHead } from '../components/ui'
import { StatsPanel } from '../components/StatsPanel'
import { useDuo } from '../lib/duo'

export function StatisticsPage() {
  const l = useDuo()
  return (
    <div className="page-pad mx-auto max-w-[1320px]">
      <PageHead title={l('Statistik', 'Statistics')} sub={l('Wer spielt, wann am meisten los ist und wie lange deine Server laufen.', 'Who plays, when it gets busy and how long your servers run.')} />
      <StatsPanel />
    </div>
  )
}
