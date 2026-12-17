# Words that come back everywhere

Everyone who translates Fileflop's page uses these, so the same thing has the same name on every screen.
How the tables work, and how to wrap a file: `crates/web/src/lang.rs` (its first comment).

## How to write

- **Address:** Dutch *je*, German *Sie*, French *vous*, Spanish *usted*. Wherever it reads well, no address at
  all: buttons and headings are infinitives or nouns ("Opslaan", "Speichern", "Enregistrer", "Guardar").
- **Short and plain**, as the English is. A translation may be a little longer; it may not explain more.
- **Capitals:** as in the English (a button or heading starts with a capital, the rest is lower case), except
  German nouns, which always start with a capital.
- **Holes** like `{n}` and `{name}` stay exactly as they are, spelled the same; they may move in the sentence.
- **Product and format names stay:** Fileflop, WordCraft, SheetCraft, SlideCraft, PdfCraft, Markdown, PDF, ZIP,
  FTP, S3, SMB, NFS, LDAP, OIDC, SSO, MCP, JSON, XML, CSV, AES-256.
- **Quotes:** Dutch "…", German „…“, French « … » (with spaces inside), Spanish «…». An apostrophe is '.
- **French** puts a space before `:` `;` `?` `!`.
- **One and many** are two entries (`tn`): the "one" form is only used for exactly 1 (also in French).
- **Dates:** day, then month, then year in all four ("3 mrt 2026", "3. März 2026", "3 mars 2026", "3 mar 2026").

## The words

| English | Nederlands (nl) | Deutsch (de) | Français (fr) | Español (es) |
|---|---|---|---|---|
| File | Bestand | Datei | Fichier | Archivo |
| Files | Bestanden | Dateien | Fichiers | Archivos |
| Folder | Map | Ordner | Dossier | Carpeta |
| New folder | Nieuwe map | Neuer Ordner | Nouveau dossier | Nueva carpeta |
| My files | Mijn bestanden | Meine Dateien | Mes fichiers | Mis archivos |
| Shared section | Gedeelde ruimte | Gemeinsamer Bereich | Espace partagé | Espacio compartido |
| Shared sections | Gedeelde ruimtes | Gemeinsame Bereiche | Espaces partagés | Espacios compartidos |
| External storage | Externe opslag | Externer Speicher | Stockage externe | Almacenamiento externo |
| Mount (a mounted source) | Gekoppelde opslag | Eingebundener Speicher | Stockage monté | Almacenamiento montado |
| Place (where files are) | Plek | Ort | Emplacement | Ubicación |
| Photos | Foto's | Fotos | Photos | Fotos |
| Recent | Recent | Zuletzt | Récents | Recientes |
| Starred | Met ster | Markiert | Favoris | Destacados |
| Star (verb) / Unstar | Ster geven / Ster weghalen | Markieren / Markierung entfernen | Ajouter aux favoris / Retirer des favoris | Destacar / Quitar destacado |
| Shared by me | Door mij gedeeld | Von mir geteilt | Partagés par moi | Compartidos por mí |
| Shared with me | Met mij gedeeld | Mit mir geteilt | Partagés avec moi | Compartidos conmigo |
| Trash | Prullenbak | Papierkorb | Corbeille | Papelera |
| Move to the trash | Naar de prullenbak | In den Papierkorb | Mettre à la corbeille | Mover a la papelera |
| Empty the trash | Prullenbak legen | Papierkorb leeren | Vider la corbeille | Vaciar la papelera |
| Collection | Collectie | Sammlung | Collection | Colección |
| Collections | Collecties | Sammlungen | Collections | Colecciones |
| Scratchpad | Kladblok | Notizblock | Bloc-notes | Bloc de notas |
| Pad | Notitie | Notiz | Note | Nota |
| Settings | Instellingen | Einstellungen | Paramètres | Ajustes |
| My settings | Mijn instellingen | Meine Einstellungen | Mes paramètres | Mis ajustes |
| Control panel | Beheer | Verwaltung | Administration | Administración |
| Upload | Uploaden | Hochladen | Importer | Subir |
| Download | Downloaden | Herunterladen | Télécharger | Descargar |
| Sharing link | Deellink | Freigabelink | Lien de partage | Enlace compartido |
| Share | Delen | Teilen | Partager | Compartir |
| Sharing (with people) | Delen | Freigabe | Partage | Uso compartido |
| Rename | Naam wijzigen | Umbenennen | Renommer | Cambiar nombre |
| Move | Verplaatsen | Verschieben | Déplacer | Mover |
| Move to… | Verplaatsen naar… | Verschieben nach… | Déplacer vers… | Mover a… |
| Copy | Kopiëren | Kopieren | Copier | Copiar |
| Delete | Verwijderen | Löschen | Supprimer | Eliminar |
| Delete for good | Definitief verwijderen | Endgültig löschen | Supprimer définitivement | Eliminar definitivamente |
| Restore | Terugzetten | Wiederherstellen | Restaurer | Restaurar |
| Details | Details | Details | Détails | Detalles |
| Tags | Labels | Tags | Étiquettes | Etiquetas |
| Comments | Opmerkingen | Kommentare | Commentaires | Comentarios |
| Rating | Beoordeling | Bewertung | Note | Valoración |
| Search | Zoeken | Suchen | Rechercher | Buscar |
| Find | Zoeken | Suchen | Rechercher | Buscar |
| Sign in | Inloggen | Anmelden | Se connecter | Iniciar sesión |
| Sign out | Uitloggen | Abmelden | Se déconnecter | Cerrar sesión |
| Name | Naam | Name | Nom | Nombre |
| Password | Wachtwoord | Passwort | Mot de passe | Contraseña |
| Account | Account | Konto | Compte | Cuenta |
| Admin | Beheerder | Administrator | Administrateur | Administrador |
| Member | Lid | Mitglied | Membre | Miembro |
| User | Gebruiker | Benutzer | Utilisateur | Usuario |
| Users | Gebruikers | Benutzer | Utilisateurs | Usuarios |
| Group | Groep | Gruppe | Groupe | Grupo |
| Permission | Recht | Berechtigung | Autorisation | Permiso |
| Storage quota | Opslagquotum | Speicherkontingent | Quota de stockage | Cuota de almacenamiento |
| Encryption | Versleuteling | Verschlüsselung | Chiffrement | Cifrado |
| Encrypted | Versleuteld | Verschlüsselt | Chiffré | Cifrado |
| Key | Sleutel | Schlüssel | Clé | Clave |
| Audit log | Logboek | Protokoll | Journal d'activité | Registro de actividad |
| Theme | Thema | Design | Thème | Tema |
| Language | Taal | Sprache | Langue | Idioma |
| Default | Standaard | Standard | Par défaut | Predeterminado |
| Save | Opslaan | Speichern | Enregistrer | Guardar |
| Cancel | Annuleren | Abbrechen | Annuler | Cancelar |
| Remove | Verwijderen | Entfernen | Retirer | Quitar |
| Close | Sluiten | Schließen | Fermer | Cerrar |
| Back | Terug | Zurück | Retour | Atrás |
| Open | Openen | Öffnen | Ouvrir | Abrir |
| Look at it (view) | Bekijken | Ansehen | Afficher | Ver |
| Edit | Bewerken | Bearbeiten | Modifier | Editar |
| Edit in … | Bewerken in … | Bearbeiten in … | Modifier dans … | Editar en … |
| Size | Grootte | Größe | Taille | Tamaño |
| Kind (of file) | Soort | Art | Type | Tipo |
| Changed (date) | Gewijzigd | Geändert | Modifié | Modificado |
| Today / Yesterday | Vandaag / Gisteren | Heute / Gestern | Aujourd'hui / Hier | Hoy / Ayer |
| Zip (make one) | Als zip inpakken | Als ZIP packen | Compresser en zip | Comprimir en ZIP |
| Unzip | Uitpakken | Entpacken | Extraire | Extraer |
| Sidebar | Zijbalk | Seitenleiste | Barre latérale | Barra lateral |
| Version | Versie | Version | Version | Versión |
| E-mail | E-mail | E-Mail | E-mail | Correo |
| On / Off | Aan / Uit | An / Aus | Activé / Désactivé | Activado / Desactivado |
| Not known | Onbekend | Unbekannt | Inconnu | Desconocido |
| Set by the environment | Ingesteld door de omgeving | Durch die Umgebung festgelegt | Défini par l'environnement | Definido por el entorno |
| Branding | Huisstijl | Erscheinungsbild | Identité visuelle | Imagen de marca |
| Like the system (theme) | Zoals het systeem | Wie das System | Comme le système | Como el sistema |
