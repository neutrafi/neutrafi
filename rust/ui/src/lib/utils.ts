import { clsx, type ClassValue } from 'clsx'
import { twMerge } from 'tailwind-merge'

/** Six digits as `123 456`, like the phone shows them. */
export function formatCode(code: string): string {
  return `${code.slice(0, 3)} ${code.slice(3)}`
}

export function cn(...inputs: ClassValue[]) {
  return twMerge(clsx(inputs))
}
