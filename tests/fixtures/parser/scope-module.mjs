// Fixture de escopo (FE-02): módulo ESM com import e export.
import { readFile as ler } from "node:fs/promises";
import padrao from "node:path";

export let contador = 0;
export const config = { caminho: padrao };

export function incrementar(passo = 1) {
  contador += passo;
  return ler(config.caminho).then((texto) => texto.length + contador);
}
