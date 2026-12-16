import { LIBRARY } from '../symbols/library';
import { catalogueOf, recogniseIn, type Instance } from './instances';
import type { Node } from './model';

const CATALOGUE = catalogueOf(LIBRARY);

export function recognise(node: Node): Instance | null {
  return recogniseIn(node, CATALOGUE);
}
