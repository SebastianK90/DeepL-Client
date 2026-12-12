import assert from 'node:assert/strict';
import {messages,locales,applyLocale,t,localizedError} from '../frontend/i18n.js';
assert.deepEqual(Object.keys(locales).sort(),['cs','de','en','fr','it','ja']);
const keys=new Set();
for(const row of messages){assert.equal(row.length,6,row[0]);assert(!keys.has(row[0]),`Duplicate key: ${row[0]}`);keys.add(row[0]);for(const value of row)assert.equal(typeof value==='string'&&value.trim().length>0,true,row[0]);
 const placeholders=s=>[...s.matchAll(/\{(\w+)\}/g)].map(m=>m[1]).sort();for(const value of row)assert.deepEqual(placeholders(value),placeholders(row[0]),row[0]);}
globalThis.document={documentElement:{lang:'',style:{setProperty(){}}}};
for(const locale of Object.keys(locales)){applyLocale(locale);assert(!t('Bitte noch {seconds} Sekunden warten.',{seconds:12}).includes('{'));assert(localizedError('HTTP 429: Zu viele Anfragen. Bitte später erneut versuchen.').startsWith('HTTP 429: '));assert.equal(localizedError('Keine männliche Edge-Stimme für de-DE verfügbar.'),t('Keine männliche Edge-Stimme für {locale} verfügbar.',{locale:'de-DE'}));}
const pdfError='Empty PDF translation.';
const pdfMessages={
 de:'Leere PDF-Übersetzung.',
 en:pdfError,
 cs:'Prázdný překlad PDF.',
 fr:'Traduction PDF vide.',
 ja:'PDF の翻訳が空です。',
 it:'Traduzione PDF vuota.'
};
for(const [locale,expected] of Object.entries(pdfMessages)){applyLocale(locale);assert.equal(localizedError(pdfError),expected,`PDF error must use ${locale}`);}
// The backend reports errors in English; every UI language must still get its own text.
applyLocale('de');
assert.equal(localizedError('Document translation cancelled.'),'Dokumentübersetzung abgebrochen.');
assert.equal(localizedError('Please wait 7 more seconds.'),'Bitte noch 7 Sekunden warten.');
assert.equal(localizedError('No male Edge voice available for pl-PL.'),'Keine männliche Edge-Stimme für pl-PL verfügbar.');
assert.equal(localizedError('Wayland portal unavailable: no bus. Paste the clipboard into the window.'),'Wayland-Portal nicht verfügbar: no bus. Zwischenablage im Fenster einfügen.');
assert.equal(localizedError('PDF replacement font missing: /x.ttf'),'PDF-Ersatzschrift fehlt: /x.ttf');
assert.equal(localizedError('HTTP 429: Too many requests. Please try again later.').startsWith('HTTP 429: Zu viele'),true);
applyLocale('fr');assert.equal(localizedError('Document translation cancelled.'),'Traduction du document annulée.');
applyLocale('en');assert.equal(localizedError('Some unknown detail.'),'Some unknown detail.');
console.log(`Locale catalog passed: ${messages.length} complete messages, six languages, unique keys, matching placeholders.`);
