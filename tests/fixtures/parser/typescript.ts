import type { User } from "./user";

export interface Point {
  x: number;
  y: number;
}

export type ID = string | number;

export enum Color {
  Red,
  Green = "green",
}

export namespace Geometry {
  export const scale = 2;

  export function double(value: number): number {
    return value * scale;
  }
}

export function distance(a: Point, b: Point): number {
  const dx = a.x - b.x;
  const dy = a.y - b.y;
  return Math.sqrt(dx * dx + dy * dy);
}

export class Counter {
  private value: number;

  constructor(start: number = 0) {
    this.value = start;
  }

  increment(step: number = 1): number {
    this.value += step;
    return this.value;
  }
}
