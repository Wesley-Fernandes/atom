// Módulo ES válido com importação, exportação nomeada e exportação padrão.
import { readFile } from "node:fs/promises";

export const nome = "atom";

export default async function carregar(caminho) {
  return readFile(caminho, "utf8");
}
