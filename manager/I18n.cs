// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.IO;

internal static class I18n {
    static readonly string Language=Path.Combine(Manager.Root,"language");
    internal static bool English=Read();
    internal static bool Restart;
    static bool Read(){
        if(File.Exists(Language)){
            string language=File.ReadAllText(Language).Trim();
            if(language=="en"||language=="ja")return language=="en";
        }
        return true;
    }
    internal static string T(string ja,string en){return English?en:ja;}
    internal static void Switch(){
        File.WriteAllText(Language,English?"ja":"en");
        English=!English;
        Restart=true;
    }
}
