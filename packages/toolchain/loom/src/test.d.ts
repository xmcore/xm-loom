export function describe(name: string, fn: () => void): void
export namespace describe {
  export function skip(name: string, fn: () => void): void
  export function only(name: string, fn: () => void): void
  export function each<T>(cases: T[]): (name: string, fn: (...args: any[]) => void) => void
}
export function it(name: string, fn: () => void | Promise<void>, timeout?: number): void
export namespace it {
  export function skip(name: string, fn?: () => void | Promise<void>): void
  export function only(name: string, fn: () => void | Promise<void>, timeout?: number): void
  export function each<T>(cases: T[]): (name: string, fn: (...args: any[]) => void | Promise<void>) => void
}
export const test: typeof it
export function beforeAll(fn: () => void | Promise<void>): void
export function afterAll(fn: () => void | Promise<void>): void
export function beforeEach(fn: () => void | Promise<void>): void
export function afterEach(fn: () => void | Promise<void>): void
export const expect: any
export const vi: any
