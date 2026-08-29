/**
 * 发现 / 三选助手：只展示 Power.log EntityChoices 里出现的候选，不猜。
 */

export interface DiscoverChoiceCard {
  entityId: number;
  cardId: string;
}

export interface DiscoverChoice {
  id: number;
  playerId?: number;
  choiceType: string;
  sourceCardId?: string;
  sourceEntityId?: number;
  cards: DiscoverChoiceCard[];
}

export function discoverIsGeneral(choiceType: string): boolean {
  return choiceType.toUpperCase() === 'GENERAL';
}

export function discoverShouldShow(
  choice: DiscoverChoice | null | undefined,
  mine: boolean,
): boolean {
  return !!choice && mine && discoverIsGeneral(choice.choiceType) && choice.cards.length > 0;
}
