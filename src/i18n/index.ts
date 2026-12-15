import { tr, type TranslationDict } from './tr';
import { en } from './en';
import type { AppLang } from '../types';

export const TRANSLATIONS: Record<AppLang, TranslationDict> = { tr, en };
export type { TranslationDict };
