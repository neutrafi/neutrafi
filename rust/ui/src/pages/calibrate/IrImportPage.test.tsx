import { render, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { afterEach, describe, expect, it, vi } from 'vitest'
import { AppearanceProvider } from '@/components/AppearanceProvider'
import * as roomApi from '@/lib/roomApi'
import { ApiError } from '@/lib/api'
import { IrImportPage } from './IrImportPage'

const rew = (name: string, db: number) =>
  new File([`20 ${db}\n1000 0\n20000 0\n`], name, { type: 'text/plain' })

const openPage = () =>
  render(
    <AppearanceProvider>
      <IrImportPage onBack={() => {}} />
    </AppearanceProvider>,
  )
const choose = (file: File) =>
  userEvent.upload(screen.getByLabelText('Choose an impulse response or REW text file'), file)
const save = () => screen.getByRole('button', { name: 'Save correction' })

afterEach(() => vi.restoreAllMocks())

describe('IrImportPage', () => {
  it('never saves the filter of the file before under the name of a refused one', async () => {
    const user = userEvent.setup()
    openPage()
    await choose(rew('good.txt', -6))
    await waitFor(() => expect(save()).toBeEnabled())

    vi.spyOn(roomApi, 'roomImportIrFile').mockRejectedValueOnce(
      new ApiError({ code: 'room.import', message: 'The file is longer than 60 seconds.' }),
    )
    await choose(rew('refused.txt', -6))
    expect(await screen.findByText('The file is longer than 60 seconds.')).toBeInTheDocument()
    await user.click(screen.getByRole('button', { name: 'A finished correction' }))
    await new Promise((resolve) => setTimeout(resolve, 50))
    expect(save()).toBeDisabled()
  })

  it('keeps the filter of the last choice when an older design finishes late', async () => {
    const design = roomApi.roomDesign
    let finishFirst = () => {}
    const first = new Promise<void>((resolve) => (finishFirst = resolve))
    vi.spyOn(roomApi, 'roomDesign').mockImplementationOnce(async (request) => {
      const result = await design(request)
      await first
      return result
    })
    const saved = vi.spyOn(roomApi, 'roomSaveProfile')
    const user = userEvent.setup()
    openPage()
    await choose(rew('curve.txt', -6))
    await user.click(await screen.findByRole('button', { name: 'A finished correction' }))
    await waitFor(() => expect(roomApi.roomDesign).toHaveBeenCalledTimes(2))
    finishFirst()
    await waitFor(() => expect(save()).toBeEnabled())
    await user.click(save())
    await waitFor(() => expect(saved).toHaveBeenCalled())
    // A finished correction is played as it is, without a room target.
    expect(saved.mock.calls[0][0].design.roomTarget ?? null).toBeNull()
  })
})
